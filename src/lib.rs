//! DMX512 output for `esp-hal`.
//!
//! Drives a DMX universe out of a UART TX pin into an RS-485 transceiver
//! (MAX485 or similar). The crate is `no_std`, async (Embassy), and has no
//! radio or board dependencies, so it can be dropped into any esp-hal project.
//!
//! - [`Universe`]: the 512 channel values, shared between tasks (a BLE or
//!   HTTP handler writes, the DMX task reads).
//! - `DmxOutput` (feature `hal`, enabled by every chip feature): owns the
//!   UART and sends frames (break, mark-after-break, start code, slots).
//! - [`Fixture`]: a description of a fixture's channel layout (names, hints,
//!   defaults); ready-made ones live in [`fixtures`].
//!
//! ```rust,ignore
//! static UNIVERSE: Universe = Universe::new();
//!
//! let mut dmx = DmxOutput::new(peripherals.UART1, peripherals.GPIO4, DmxConfig::default())?
//!     .with_enable_pin(peripherals.GPIO5);
//! UNIVERSE.write(1, &[0, 0, 128, 0, 0, 0, 0, 255]);
//! dmx.run(&UNIVERSE).await; // never returns
//! ```
//!
//! # Timing
//!
//! DMX512 (ANSI E1.11) sets *minimums* for the timing and generous maximums:
//!
//! | | minimum | maximum |
//! |---|---|---|
//! | break | 88 µs | 1 s |
//! | mark-after-break | 8 µs (12 µs recommended) | 1 s |
//! | time between slots | 0 | 1 s |
//! | break to break | 1204 µs | 1.25 s |
//!
//! The break (96 µs) and mark-after-break (20 µs) are busy-waited, so they are
//! never *shorter* than configured. Interrupts (Wi-Fi, BLE) can still make
//! them, or the gaps between slots while the UART FIFO is refilled, a little
//! *longer*, which the standard allows: receivers resynchronise on every
//! break. If a fixture is unusually picky, run the DMX task in a
//! higher-priority executor (e.g. an `InterruptExecutor`) and check the
//! line with an oscilloscope triggered on the break (low pulse > 88 µs on
//! the TX pin).
#![cfg_attr(not(test), no_std)]

mod fixture;
pub mod fixtures;
#[cfg(feature = "hal")]
mod output;
mod universe;

pub use fixture::{Channel, Fixture};
#[cfg(feature = "hal")]
pub use output::{DMX_BAUD, DmxConfig, DmxOutput};
pub use universe::Universe;

/// Number of slots (channels) in a DMX512 universe.
pub const UNIVERSE_SIZE: usize = 512;
