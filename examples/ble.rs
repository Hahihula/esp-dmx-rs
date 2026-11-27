//! Control the fixture over Bluetooth LE.
//!
//! Advertises as "ESP-DMX" with one GATT characteristic holding the
//! fixture's 12 channel values. Open `web/ble.html` (over HTTPS or
//! localhost) in Chrome/Edge, connect, and move the sliders.
//!
//!   cargo run --release --example ble
#![no_std]
#![no_main]

mod common;

use embassy_executor::Spawner;
use embassy_futures::join::join;
use esp_backtrace as _;
use esp_hal::{clock::CpuClock, timer::timg::TimerGroup};
use esp_radio::ble::controller::BleConnector;
use log::{info, warn};
use trouble_host::prelude::*;

extern crate alloc;

esp_bootloader_esp_idf::esp_app_desc!();

const NAME: &str = "ESP-DMX";
const CHANNELS: usize = common::FIXTURE.channel_count();
const CONNECTIONS_MAX: usize = 1;
const L2CAP_CHANNELS_MAX: usize = 2;

#[gatt_server]
struct Server {
    dmx: DmxService,
}

#[gatt_service(uuid = "5f524d58-0001-4dcc-8b47-2d6d78636f6e")]
struct DmxService {
    /// Fixture channel values: byte 0 = fixture channel 1. A shorter write
    /// updates only the leading channels.
    #[characteristic(uuid = "5f524d58-0002-4dcc-8b47-2d6d78636f6e", read, write)]
    channels: [u8; CHANNELS],
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 64 * 1024);
    esp_alloc::heap_allocator!(size: 32 * 1024);

    let timg0 = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timg0.timer0, p.FROM_CPU_INTR0);

    common::start_dmx(&spawner, p.UART1, p.GPIO4, p.GPIO5, p.GPIO8);

    let connector = BleConnector::new(p.BT, Default::default()).expect("BLE init");
    let controller: ExternalController<_, 20> = ExternalController::new(connector);
    run_ble(controller).await
}

async fn run_ble<C: Controller>(controller: C) -> ! {
    let address = Address::random([0xff, 0x8f, 0x1a, 0x05, 0xe4, 0xfe]);
    info!("[ble] address {:?}", address);

    let mut resources: HostResources<_, DefaultPacketPool, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX> =
        HostResources::new();
    let stack = trouble_host::new(controller, &mut resources)
        .set_random_address(address)
        .build();
    let mut runner = stack.runner();
    let mut peripheral = stack.peripheral();

    let server = Server::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: NAME,
        appearance: &appearance::light_fixtures::GENERIC_LIGHT_FIXTURES,
    }))
    .expect("GATT server");

    let host = async {
        loop {
            if let Err(e) = runner.run().await {
                warn!("[ble] host error: {:?}", e);
            }
        }
    };
    let app = async {
        loop {
            match advertise(&mut peripheral, &server).await {
                Ok(conn) => gatt_events(&server, &conn).await,
                Err(e) => warn!("[adv] error: {:?}", e),
            }
        }
    };
    join(host, app).await;
    unreachable!()
}

async fn gatt_events<P: PacketPool>(server: &Server<'_>, conn: &GattConnection<'_, '_, P>) {
    let handle = server.dmx.channels.handle;
    // Show the current values on read.
    let mut current = [0u8; CHANNELS];
    common::fixture_values(&mut current);
    let _ = server.set(&server.dmx.channels, &current);

    loop {
        match conn.next().await {
            GattConnectionEvent::Disconnected { reason } => {
                info!("[gatt] disconnected: {:?}", reason);
                return;
            }
            GattConnectionEvent::Gatt { event } => {
                if let GattEvent::Write(write) = &event
                    && write.handle() == handle
                {
                    write.with_data(|offset, data| {
                        let mut values = [0u8; CHANNELS];
                        common::fixture_values(&mut values);
                        let end = (offset + data.len()).min(CHANNELS);
                        if offset < end {
                            values[offset..end].copy_from_slice(&data[..end - offset]);
                            common::set_fixture_values(&values);
                        }
                        info!("[gatt] channels write @{}: {:?}", offset, data);
                    });
                }
                match event.accept() {
                    Ok(reply) => reply.send().await,
                    Err(e) => warn!("[gatt] reply error: {:?}", e),
                }
            }
            _ => {}
        }
    }
}

async fn advertise<'values, 'server, C: Controller>(
    peripheral: &mut Peripheral<'values, C, DefaultPacketPool>,
    server: &'server Server<'values>,
) -> Result<GattConnection<'values, 'server, DefaultPacketPool>, BleHostError<C::Error>> {
    let mut adv_data = [0; 31];
    let len = AdStructure::encode_slice(
        &[
            AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
            AdStructure::CompleteLocalName(NAME.as_bytes()),
        ],
        &mut adv_data[..],
    )?;
    let advertiser = peripheral
        .advertise(
            &Default::default(),
            Advertisement::ConnectableScannableUndirected {
                adv_data: &adv_data[..len],
                scan_data: &[],
            },
        )
        .await?;
    info!("[adv] advertising as {}", NAME);
    let conn = advertiser.accept().await?.with_attribute_server(server)?;
    info!("[adv] connected");
    Ok(conn)
}
