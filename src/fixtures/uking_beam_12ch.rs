//! U'King 120W LED beam moving head, 12-channel mode.
//!
//! Sold as: "U'King 120W LED Beam Moving Head Light RGB Color Mixing 8 Patterns
//! DMX Effect Light Rotating Stage Light for DJ Show Party KTV" (listing title).
//!
//! Channel table from the fixture's printed manual ("12 Channel" table).
//! Despite "RGB Color Mixing" in the title, color is a single preset-index
//! channel, not three RGB channels.
//!
//! Fixture menu: set DMX mode to 12 channels and the start address (e.g. d001).
//!
//! Two channels need care:
//! - [`ch::AUTO_MODE`] gates everything: above 59 the head runs its built-in
//!   auto/sound programs and ignores the other channels.
//! - [`ch::RESET`] resets the head if held at 250-255 for ~5 s.

use crate::{Channel, Fixture};

/// 0-based channel offsets (add to the fixture's DMX address minus one).
pub mod ch {
    pub const PAN: usize = 0;
    pub const PAN_FINE: usize = 1;
    pub const TILT: usize = 2;
    pub const TILT_FINE: usize = 3;
    pub const COLOR: usize = 4;
    pub const GOBO: usize = 5;
    pub const STROBE: usize = 6;
    pub const DIMMER: usize = 7;
    pub const MOTOR_SPEED: usize = 8;
    pub const AUTO_MODE: usize = 9;
    pub const RESET: usize = 10;
    pub const LIGHT_STRIPS: usize = 11;
}

/// Color wheel values (channel 5).
pub mod color {
    pub const WHITE: u8 = 0;
    pub const RED: u8 = 10;
    pub const YELLOW: u8 = 20;
    pub const BLUE: u8 = 30;
    pub const GREEN: u8 = 40;
    pub const ORANGE: u8 = 50;
    pub const PINK: u8 = 60;
    pub const LIGHT_BLUE: u8 = 70;
    /// 140-255: automatic color change, slow to fast.
    pub const AUTO: u8 = 140;
}

/// U'King 120W LED beam moving head in 12-channel mode.
///
/// Defaults are all 0: dimmer closed (dark), DMX control active (auto mode
/// 0-59), no reset.
pub const UKING_BEAM_12CH: Fixture = Fixture {
    name: "U'King 120W LED Beam Moving Head",
    mode: "12 channel",
    channels: &[
        Channel::new("Pan", 0, "0-255"),
        Channel::new("Pan fine", 0, "0-255"),
        Channel::new("Tilt", 0, "0-255"),
        Channel::new("Tilt fine", 0, "0-255"),
        Channel::new(
            "Color",
            0,
            "0-9 white, 10-19 red, 20-29 yellow, 30-39 blue, 40-49 green, 50-59 orange, \
             60-69 pink, 70-79 light blue, 80-139 two-color mixes, 140-255 auto change slow to fast",
        ),
        Channel::new(
            "Gobo",
            0,
            "0-7 open, 8-63 fixed gobo, 64-127 shaking gobo, 128-255 auto change slow to fast",
        ),
        Channel::new("Strobe", 0, "0-255"),
        Channel::new("Dimmer", 0, "0-255"),
        Channel::new("Motor speed", 0, "0-255, fast to slow (pan/tilt)"),
        Channel::new(
            "Auto mode",
            0,
            "0-59 DMX control (keep here!), 60-159 auto programs, 160-255 sound programs",
        ),
        Channel::new("Reset", 0, "hold 250-255 for ~5 s to reset the head"),
        Channel::new("Light strips", 0, "5-109 fixed color, 110-255 auto color cycling"),
    ],
};
