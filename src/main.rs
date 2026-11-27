#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

use bt_hci::controller::ExternalController;
use core::cell::RefCell;
use critical_section::Mutex;
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::select;
use embassy_time::Timer;
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::{Level, Output, OutputConfig};
use esp_hal::timer::timg::TimerGroup;
use esp_hal::uart::{Config as UartConfig, DataBits, Parity, StopBits, Uart};
use esp_hal::Async;
use esp_radio::ble::controller::BleConnector;
use log::info;
use trouble_host::prelude::*;

extern crate alloc;

esp_bootloader_esp_idf::esp_app_desc!();

// ---------------------------------------------------------------------------
// Shared DMX channel buffer
// ---------------------------------------------------------------------------
//
// Index 0 == DMX channel 1 .. index 11 == DMX channel 12, following the
// fixture's own numbering (see README for the full map from the printed
// manual):
//   1 Pan, 2 Pan fine, 3 Tilt, 4 Tilt fine, 5 Color (preset index),
//   6 Gobo, 7 Strobe, 8 Dimming, 9 Motor speed, 10 Automatic mode
//   (must stay 0-59 for channels 1-9/12 to be DMX-controlled at all),
//   11 Reset (holding 250-255 for ~5s resets the fixture), 12 Light strips.
// BLE writes land here; the dmx_task reads it every refresh cycle. All-zero
// is a safe startup default: dimming = 0 (blacked out), automatic mode = 0
// (DMX control active), reset = 0 (no reset triggered).
const NUM_CHANNELS: usize = 12;
static CHANNELS: Mutex<RefCell<[u8; NUM_CHANNELS]>> =
    Mutex::new(RefCell::new([0u8; NUM_CHANNELS]));

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(size: 72 * 1024);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    let sw_interrupt =
        esp_hal::interrupt::software::SoftwareInterruptControl::new(peripherals.SW_INTERRUPT);
    esp_rtos::start(timg0.timer0, sw_interrupt.software_interrupt0);

    let bluetooth = peripherals.BT;
    let connector = BleConnector::new(bluetooth, Default::default()).unwrap();
    let controller: ExternalController<_, 1> = ExternalController::new(connector);

    // --- RS485 / DMX UART setup -------------------------------------------
    // TX (DI on the RS485 module)  -> GPIO4
    // DE+RE tied together on the module -> GPIO5, driven permanently HIGH
    // because we only ever transmit (a DMX controller never listens on the
    // line). Leave RO on the module unconnected.
    // Bound to `main`'s stack frame, which never returns (it awaits forever
    // below), so this pin simply stays driven high for the life of the
    // program without needing to be leaked or stored anywhere else.
    let _dmx_direction = Output::new(peripherals.GPIO5, Level::High, OutputConfig::default());

    let dmx_uart_config = UartConfig::default()
        .with_baudrate(250_000)
        .with_data_bits(DataBits::_8)
        .with_parity(Parity::None)
        .with_stop_bits(StopBits::_2);

    let dmx_uart = Uart::new(peripherals.UART1, dmx_uart_config)
        .expect("failed to configure DMX UART")
        .with_tx(peripherals.GPIO4)
        .into_async();

    spawner.spawn(dmx_task(dmx_uart).unwrap());

    // --- BLE peripheral -----------------------------------------------------
    ble_dmx_peripheral_run(controller).await;
    log::info!("BLE peripheral task exited");
}

// ---------------------------------------------------------------------------
// DMX512 transmit task
// ---------------------------------------------------------------------------
//
// Continuously frames the shared channel buffer as a DMX512 universe and
// sends it out over the UART at roughly 40 Hz, as required by DMX-controlled
// fixtures (most will drop to their "no signal" behaviour if refresh stops).
#[embassy_executor::task]
async fn dmx_task(mut uart: Uart<'static, Async>) {
    loop {
        let mut frame = [0u8; 1 + NUM_CHANNELS];
        // frame[0] stays 0x00: the DMX512 "Start Code" for standard dimmer data.
        critical_section::with(|cs| {
            let channels = CHANNELS.borrow_ref(cs);
            frame[1..].copy_from_slice(&*channels);
        });

        // BREAK: line held low for >= 92us (spec minimum is 88us). At
        // 250,000 baud one bit period is 4us, so 24 bit-times ~= 96us.
        // esp-hal 1.1 only exposes a synchronous send_break, which
        // busy-waits for the duration; negligible next to the ~23ms refresh
        // period below.
        uart.send_break(24);

        // MARK-AFTER-BREAK: line high for >= 12us before the Start Code.
        Timer::after_micros(20).await;

        if let Err(e) = uart.write_async(&frame).await {
            log::warn!("[dmx] write error: {:?}", e);
        }
        if let Err(e) = uart.flush_async().await {
            log::warn!("[dmx] flush error: {:?}", e);
        }

        // ~40 Hz refresh (well inside the 30-44 Hz range fixtures expect).
        Timer::after_millis(23).await;
    }
}

// ---------------------------------------------------------------------------
// BLE GATT server
// ---------------------------------------------------------------------------
const CONNECTIONS_MAX: usize = 1;
const L2CAP_CHANNELS_MAX: usize = 2;

#[gatt_server]
struct Server {
    dmx_service: DmxService,
}

#[gatt_service(uuid = "5f524d58-0001-4dcc-8b47-2d6d78636f6e")]
struct DmxService {
    /// Write up to 12 bytes here: byte 0 = DMX channel 1 (Pan) ... byte 11 =
    /// DMX channel 12 (Light strips). See README for the full per-channel
    /// value map. Short writes only update the leading channels; the rest
    /// of the buffer keeps its previous value.
    #[characteristic(uuid = "5f524d58-0002-4dcc-8b47-2d6d78636f6e", write, read)]
    channels: [u8; NUM_CHANNELS],
}

async fn ble_dmx_peripheral_run<C>(controller: C)
where
    C: Controller,
{
    let address: Address = Address::random([0xff, 0x8f, 0x1a, 0x05, 0xe4, 0xfe]);
    info!("Our address = {:?}", address);

    let mut resources: HostResources<DefaultPacketPool, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX> =
        HostResources::new();
    let stack = trouble_host::new(controller, &mut resources).set_random_address(address);
    let Host {
        mut peripheral,
        runner,
        ..
    } = stack.build();

    info!("Starting advertising and GATT service");
    let server = Server::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: "ESP-DMX",
        appearance: &appearance::power_device::GENERIC_POWER_DEVICE,
    }))
    .unwrap();

    let _ = join(ble_task(runner), async {
        loop {
            match advertise(&mut peripheral, &server).await {
                Ok(conn) => {
                    let a = gatt_events_task(&server, &conn);
                    let b = connection_task();
                    select(a, b).await;
                }
                Err(e) => {
                    info!("[adv] error: {:?}", e);
                }
            }
        }
    })
    .await;
}

async fn ble_task<C: Controller, P: PacketPool>(mut runner: Runner<'_, C, P>) {
    loop {
        if let Err(e) = runner.run().await {
            info!("[ble_task] error: {:?}", e);
        }
    }
}

async fn connection_task() {
    loop {
        embassy_time::Timer::after_secs(30).await;
    }
}

async fn gatt_events_task<P: PacketPool>(
    server: &Server<'_>,
    conn: &GattConnection<'_, '_, P>,
) -> Result<(), Error> {
    let channels_char = server.dmx_service.channels;
    loop {
        match conn.next().await {
            GattConnectionEvent::Disconnected { .. } => break,
            GattConnectionEvent::Gatt { event } => {
                match &event {
                    GattEvent::Write(event) => {
                        if event.handle() == channels_char.handle {
                            let data = event.data();
                            let n = core::cmp::min(data.len(), NUM_CHANNELS);
                            critical_section::with(|cs| {
                                let mut channels = CHANNELS.borrow_ref_mut(cs);
                                channels[..n].copy_from_slice(&data[..n]);
                            });
                            info!("[gatt] channels write: {:?}", &data[..n]);
                        }
                    }
                    GattEvent::Read(_) => {}
                    _ => {}
                };
                match event.accept() {
                    Ok(reply) => reply.send().await,
                    Err(e) => info!("[gatt] error sending response: {:?}", e),
                };
            }
            _ => {}
        }
    }
    info!("[gatt] disconnected");
    Ok(())
}

async fn advertise<'values, 'server, C: Controller>(
    peripheral: &mut Peripheral<'values, C, DefaultPacketPool>,
    server: &'server Server<'values>,
) -> Result<GattConnection<'values, 'server, DefaultPacketPool>, BleHostError<C::Error>> {
    let mut advertiser_data = [0; 31];
    let len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteLocalName(b"ESP-DMX"),
        ],
        &mut advertiser_data[..],
    )?;
    let advertiser = peripheral
        .advertise(
            &Default::default(),
            Advertisement::ConnectableScannableUndirected {
                adv_data: &advertiser_data[..len],
                scan_data: &[],
            },
        )
        .await?;
    info!("[adv] advertising");
    let conn = advertiser.accept().await?.with_attribute_server(server)?;
    info!("[adv] connection established");
    Ok(conn)
}
