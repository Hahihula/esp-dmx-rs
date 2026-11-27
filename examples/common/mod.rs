//! Board and fixture setup shared by the examples.
//!
//! Board: ESP32-C3 SuperMini + MAX485 (see README for the wiring).
//!   GPIO4 -> MAX485 DI (UART1 TX)
//!   GPIO5 -> MAX485 DE + /RE
//!   GPIO8    on-board blue LED (active low), blinks while DMX is sent
#![allow(dead_code)]

use embassy_executor::Spawner;
use esp_dmx::{DmxConfig, DmxOutput, Fixture, Universe, fixtures::UKING_BEAM_12CH};
use esp_hal::{
    gpio::{Level, Output, OutputConfig},
    peripherals::{GPIO4, GPIO5, GPIO8, UART1},
};
use log::info;

/// The fixture on the line.
pub const FIXTURE: Fixture = UKING_BEAM_12CH;

/// DMX start address set in the fixture's menu (shown as "d001").
pub const DMX_ADDRESS: u16 = 1;

const _: () = assert!(FIXTURE.fits_at(DMX_ADDRESS), "fixture doesn't fit at DMX_ADDRESS");

/// The universe sent on the DMX line. Control code writes here.
pub static UNIVERSE: Universe = Universe::new();

/// Read the fixture's current channel values.
pub fn fixture_values(out: &mut [u8]) -> usize {
    let n = out.len().min(FIXTURE.channel_count());
    UNIVERSE.read(DMX_ADDRESS, &mut out[..n])
}

/// Set the fixture's leading channels (index 0 = fixture channel 1).
pub fn set_fixture_values(values: &[u8]) -> usize {
    let n = values.len().min(FIXTURE.channel_count());
    UNIVERSE.write(DMX_ADDRESS, &values[..n])
}

/// Set up the DMX output on the board pins and spawn the transmit task.
pub fn start_dmx(
    spawner: &Spawner,
    uart: UART1<'static>,
    tx: GPIO4<'static>,
    enable: GPIO5<'static>,
    led: GPIO8<'static>,
) {
    let _ = FIXTURE.apply_defaults(&UNIVERSE, DMX_ADDRESS); // fits: checked at compile time
    let dmx = DmxOutput::new(uart, tx, DmxConfig::default())
        .expect("DMX UART config")
        .with_enable_pin(enable);
    let led = Output::new(led, Level::High, OutputConfig::default());
    spawner.spawn(dmx_task(dmx, led).unwrap());
}

#[embassy_executor::task]
async fn dmx_task(mut dmx: DmxOutput<'static>, mut led: Output<'static>) {
    info!(
        "[dmx] {} ({}) at address {}, {} slots per frame",
        FIXTURE.name,
        FIXTURE.mode,
        DMX_ADDRESS,
        dmx.config().slots
    );
    let first = DMX_ADDRESS as usize - 1;
    let end = first + FIXTURE.channel_count();
    // Log only when the fixture's values change (at most every ~0.5 s), so
    // the serial console stays usable for Wi-Fi provisioning prompts.
    let mut logged = [0u8; FIXTURE.channel_count()];
    let mut first_frame = true;
    dmx.run_with(&UNIVERSE, |frames, slots| {
        if frames % 20 == 0 {
            led.toggle();
            let now = &slots[first..end];
            if first_frame || now != logged {
                info!("[dmx] frame {}, fixture: {:?}", frames, now);
                logged.copy_from_slice(now);
                first_frame = false;
            }
        }
    })
    .await
}
