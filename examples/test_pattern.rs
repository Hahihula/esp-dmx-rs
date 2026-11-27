//! Hardware check without any radio: the head turns on white and pans
//! slowly back and forth. If it moves, the ESP -> MAX485 -> cable -> fixture
//! path is good.
//!
//!   cargo run --release --example test_pattern
#![no_std]
#![no_main]

mod common;

use common::{DMX_ADDRESS, UNIVERSE};
use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_backtrace as _;
use esp_dmx::fixtures::uking_beam_12ch::{ch, color};
use esp_hal::{clock::CpuClock, timer::timg::TimerGroup};
use log::info;

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let p = esp_hal::init(esp_hal::Config::default().with_cpu_clock(CpuClock::max()));
    let timg0 = TimerGroup::new(p.TIMG0);
    esp_rtos::start(timg0.timer0, p.FROM_CPU_INTR0);

    common::start_dmx(&spawner, p.UART1, p.GPIO4, p.GPIO5, p.GPIO8);
    info!("[test] TEST PATTERN: white, full dimmer, pan sweeping");

    let channel = |offset: usize| DMX_ADDRESS + offset as u16;
    UNIVERSE.set(channel(ch::TILT), 128);
    UNIVERSE.set(channel(ch::COLOR), color::WHITE);
    UNIVERSE.set(channel(ch::DIMMER), 255);

    // Triangle sweep of pan between 64 and 192, ~10 s per cycle.
    let mut step: u32 = 0;
    loop {
        let phase = (step % 200) as i32;
        let tri = if phase < 100 { phase } else { 200 - phase };
        UNIVERSE.set(channel(ch::PAN), (64 + tri * 128 / 100) as u8);
        step = step.wrapping_add(1);
        Timer::after_millis(50).await;
    }
}
