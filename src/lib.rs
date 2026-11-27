//! DMX512 output for `esp-hal`.
//!
//! Drives a DMX universe out of a UART TX pin into an RS-485 transceiver
//! (MAX485 or similar). The crate is `no_std`, async (Embassy), and has no
//! radio or board dependencies, so it can be dropped into any esp-hal project.
//!
//! - [`Universe`]: the 512 channel values, shared between tasks (a BLE or
//!   HTTP handler writes, the DMX task reads).
//! - [`DmxOutput`]: owns the UART and sends frames (break, mark-after-break,
//!   start code, slots) in a loop.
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
#![no_std]

mod fixture;
pub mod fixtures;
mod output;
mod universe;

pub use fixture::{Channel, Fixture};
pub use output::{DMX_BAUD, DmxConfig, DmxOutput};
pub use universe::Universe;

/// Number of slots (channels) in a DMX512 universe.
pub const UNIVERSE_SIZE: usize = 512;
