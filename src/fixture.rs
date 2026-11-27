use core::fmt::{self, Write};

use crate::Universe;

/// One channel of a fixture's DMX personality.
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    /// Short name, e.g. "Pan".
    pub name: &'static str,
    /// Value written by [`Fixture::apply_defaults`]: should be safe (dark,
    /// no reset, DMX control enabled).
    pub default: u8,
    /// What the value ranges do, for UIs.
    pub hint: &'static str,
}

impl Channel {
    /// A channel with the given name, default value and hint.
    pub const fn new(name: &'static str, default: u8, hint: &'static str) -> Self {
        Self {
            name,
            default,
            hint,
        }
    }
}

/// A fixture's channel layout in one DMX mode ("personality").
///
/// The fixture reads `channels.len()` consecutive channels starting at the
/// DMX address set in its menu.
#[derive(Debug, Clone, Copy)]
pub struct Fixture {
    /// Model name.
    pub name: &'static str,
    /// DMX mode, e.g. "12 channel".
    pub mode: &'static str,
    /// Channels in order: index 0 is the fixture's first channel.
    pub channels: &'static [Channel],
}

impl Fixture {
    /// Number of channels the fixture uses.
    pub const fn channel_count(&self) -> usize {
        self.channels.len()
    }

    /// Write every channel's default value at `address`.
    pub fn apply_defaults(&self, universe: &Universe, address: u16) {
        for (i, ch) in self.channels.iter().enumerate() {
            universe.set(address + i as u16, ch.default);
        }
    }

    /// Write the fixture description and its current values in `universe`
    /// as JSON:
    ///
    /// `{"name":..,"mode":..,"address":1,"channels":[{"name":..,"hint":..,"default":0,"value":0},..]}`
    pub fn write_json(&self, out: &mut impl Write, universe: &Universe, address: u16) -> fmt::Result {
        out.write_str("{\"name\":")?;
        json_str(out, self.name)?;
        out.write_str(",\"mode\":")?;
        json_str(out, self.mode)?;
        write!(out, ",\"address\":{address},\"channels\":[")?;
        for (i, ch) in self.channels.iter().enumerate() {
            if i > 0 {
                out.write_char(',')?;
            }
            let value = universe.get(address + i as u16).unwrap_or(0);
            out.write_str("{\"name\":")?;
            json_str(out, ch.name)?;
            out.write_str(",\"hint\":")?;
            json_str(out, ch.hint)?;
            write!(out, ",\"default\":{},\"value\":{value}}}", ch.default)?;
        }
        out.write_str("]}")
    }
}

fn json_str(out: &mut impl Write, s: &str) -> fmt::Result {
    out.write_char('"')?;
    for c in s.chars() {
        match c {
            '"' => out.write_str("\\\"")?,
            '\\' => out.write_str("\\\\")?,
            c if (c as u32) < 0x20 => write!(out, "\\u{:04x}", c as u32)?,
            c => out.write_char(c)?,
        }
    }
    out.write_char('"')
}
