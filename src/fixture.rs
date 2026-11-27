use core::fmt::{self, Write};

use crate::{UNIVERSE_SIZE, Universe};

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

    /// Whether all channels fit in the universe when the fixture is set to
    /// `address` (1-based). Usable in a `const` assertion:
    ///
    /// ```rust,ignore
    /// const _: () = assert!(MY_FIXTURE.fits_at(DMX_ADDRESS));
    /// ```
    pub const fn fits_at(&self, address: u16) -> bool {
        let address = address as usize;
        address >= 1 && address - 1 + self.channels.len() <= UNIVERSE_SIZE
    }

    /// Write every channel's default value at `address`. Returns how many
    /// channels were written: less than [`channel_count`](Self::channel_count)
    /// if the fixture doesn't fit (see [`fits_at`](Self::fits_at)).
    pub fn apply_defaults(&self, universe: &Universe, address: u16) -> usize {
        let mut written = 0;
        for (i, ch) in self.channels.iter().enumerate() {
            match channel_address(address, i) {
                Some(addr) if universe.set(addr, ch.default) => written += 1,
                _ => break,
            }
        }
        written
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
            let value = channel_address(address, i)
                .and_then(|addr| universe.get(addr))
                .unwrap_or(0);
            out.write_str("{\"name\":")?;
            json_str(out, ch.name)?;
            out.write_str(",\"hint\":")?;
            json_str(out, ch.hint)?;
            write!(out, ",\"default\":{},\"value\":{value}}}", ch.default)?;
        }
        out.write_str("]}")
    }
}

/// DMX address of the fixture's `index`-th channel, `None` on overflow.
fn channel_address(address: u16, index: usize) -> Option<u16> {
    u16::try_from(index).ok().and_then(|i| address.checked_add(i))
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

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: Fixture = Fixture {
        name: "Test",
        mode: "3 channel",
        channels: &[
            Channel::new("Red", 1, "0-255"),
            Channel::new("Green", 2, "0-255"),
            Channel::new("Blue", 3, "0-255"),
        ],
    };

    #[test]
    fn fits_at_checks_both_ends() {
        assert!(!TEST.fits_at(0));
        assert!(TEST.fits_at(1));
        assert!(TEST.fits_at(510));
        assert!(!TEST.fits_at(511));
        assert!(!TEST.fits_at(u16::MAX));
    }

    #[test]
    fn apply_defaults_writes_at_address() {
        let u = Universe::new();
        assert_eq!(TEST.apply_defaults(&u, 100), 3);
        assert_eq!(u.get(99), Some(0));
        assert_eq!(u.get(100), Some(1));
        assert_eq!(u.get(101), Some(2));
        assert_eq!(u.get(102), Some(3));
        assert_eq!(u.get(103), Some(0));
    }

    #[test]
    fn apply_defaults_stops_at_universe_end() {
        let u = Universe::new();
        assert_eq!(TEST.apply_defaults(&u, 511), 2);
        assert_eq!(u.get(511), Some(1));
        assert_eq!(u.get(512), Some(2));
        assert_eq!(TEST.apply_defaults(&u, 0), 0);
        assert_eq!(TEST.apply_defaults(&u, u16::MAX), 0);
    }

    #[test]
    fn json_is_valid_and_complete() {
        let u = Universe::new();
        TEST.apply_defaults(&u, 7);
        u.set(8, 200);
        let mut out = String::new();
        TEST.write_json(&mut out, &u, 7).unwrap();

        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], "Test");
        assert_eq!(v["mode"], "3 channel");
        assert_eq!(v["address"], 7);
        let channels = v["channels"].as_array().unwrap();
        assert_eq!(channels.len(), 3);
        assert_eq!(channels[1]["name"], "Green");
        assert_eq!(channels[1]["default"], 2);
        assert_eq!(channels[1]["value"], 200);
    }

    #[test]
    fn json_escapes_special_characters() {
        const NASTY: Fixture = Fixture {
            name: "quote \" backslash \\ slash / newline \n tab \t \u{1} unicode \u{2192}",
            mode: "",
            channels: &[],
        };
        let mut out = String::new();
        NASTY.write_json(&mut out, &Universe::new(), 1).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], NASTY.name);
    }

    #[test]
    fn uking_definition_is_consistent() {
        let f = crate::fixtures::UKING_BEAM_12CH;
        assert_eq!(f.channel_count(), 12);
        assert!(f.fits_at(1));
        assert!(f.fits_at(501));
        assert!(!f.fits_at(502));
        let mut out = String::new();
        f.write_json(&mut out, &Universe::new(), 1).unwrap();
        serde_json::from_str::<serde_json::Value>(&out).unwrap();
    }
}
