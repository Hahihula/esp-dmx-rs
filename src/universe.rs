use core::cell::RefCell;

use critical_section::Mutex;

use crate::UNIVERSE_SIZE;

/// The 512 channel values of one DMX universe.
///
/// Safe to share as a `static` between tasks and interrupt handlers; every
/// access is a short critical section. Channels are addressed the DMX way:
/// 1-based, `1..=512`.
pub struct Universe {
    slots: Mutex<RefCell<[u8; UNIVERSE_SIZE]>>,
}

impl Universe {
    /// A universe with every channel at 0.
    pub const fn new() -> Self {
        Self {
            slots: Mutex::new(RefCell::new([0; UNIVERSE_SIZE])),
        }
    }

    /// Set one channel. Returns `false` if `channel` is outside `1..=512`.
    pub fn set(&self, channel: u16, value: u8) -> bool {
        self.write(channel, &[value]) == 1
    }

    /// Value of one channel, or `None` if `channel` is outside `1..=512`.
    pub fn get(&self, channel: u16) -> Option<u8> {
        let mut out = [0];
        (self.read(channel, &mut out) == 1).then_some(out[0])
    }

    /// Write consecutive channels starting at `start`. Values past channel
    /// 512 are dropped. Returns how many channels were written.
    pub fn write(&self, start: u16, values: &[u8]) -> usize {
        let Some((begin, n)) = span(start, values.len()) else {
            return 0;
        };
        critical_section::with(|cs| {
            self.slots.borrow_ref_mut(cs)[begin..begin + n].copy_from_slice(&values[..n]);
        });
        n
    }

    /// Read consecutive channels starting at `start` into `out`. Returns how
    /// many channels were read.
    pub fn read(&self, start: u16, out: &mut [u8]) -> usize {
        let Some((begin, n)) = span(start, out.len()) else {
            return 0;
        };
        critical_section::with(|cs| {
            out[..n].copy_from_slice(&self.slots.borrow_ref(cs)[begin..begin + n]);
        });
        n
    }

    /// Copy the whole universe (index 0 = channel 1).
    pub fn snapshot(&self, out: &mut [u8; UNIVERSE_SIZE]) {
        critical_section::with(|cs| out.copy_from_slice(&*self.slots.borrow_ref(cs)));
    }

    /// Set every channel to 0 (blackout).
    pub fn clear(&self) {
        critical_section::with(|cs| self.slots.borrow_ref_mut(cs).fill(0));
    }
}

impl Default for Universe {
    fn default() -> Self {
        Self::new()
    }
}

/// 0-based start index and clamped length for `len` channels from `start`.
fn span(start: u16, len: usize) -> Option<(usize, usize)> {
    let start = start as usize;
    if start == 0 || start > UNIVERSE_SIZE {
        return None;
    }
    let begin = start - 1;
    Some((begin, len.min(UNIVERSE_SIZE - begin)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_dark() {
        let u = Universe::new();
        let mut all = [1u8; UNIVERSE_SIZE];
        u.snapshot(&mut all);
        assert!(all.iter().all(|&v| v == 0));
    }

    #[test]
    fn set_get_bounds() {
        let u = Universe::new();
        assert!(u.set(1, 10));
        assert!(u.set(512, 20));
        assert!(!u.set(0, 30));
        assert!(!u.set(513, 40));
        assert_eq!(u.get(1), Some(10));
        assert_eq!(u.get(512), Some(20));
        assert_eq!(u.get(0), None);
        assert_eq!(u.get(513), None);
    }

    #[test]
    fn write_is_clamped_at_the_end() {
        let u = Universe::new();
        assert_eq!(u.write(510, &[1, 2, 3, 4, 5]), 3);
        assert_eq!(u.get(510), Some(1));
        assert_eq!(u.get(512), Some(3));
        assert_eq!(u.write(0, &[9]), 0);
        assert_eq!(u.write(513, &[9]), 0);
        assert_eq!(u.write(5, &[]), 0);
    }

    #[test]
    fn read_is_clamped_at_the_end() {
        let u = Universe::new();
        u.write(511, &[7, 8]);
        let mut out = [0xff; 4];
        assert_eq!(u.read(511, &mut out), 2);
        assert_eq!(out, [7, 8, 0xff, 0xff]);
        assert_eq!(u.read(0, &mut out), 0);
    }

    #[test]
    fn snapshot_maps_channel_1_to_index_0() {
        let u = Universe::new();
        u.set(1, 11);
        u.set(512, 22);
        let mut all = [0u8; UNIVERSE_SIZE];
        u.snapshot(&mut all);
        assert_eq!(all[0], 11);
        assert_eq!(all[511], 22);
    }

    #[test]
    fn clear_blacks_out() {
        let u = Universe::new();
        u.write(1, &[255; 20]);
        u.clear();
        assert_eq!(u.get(10), Some(0));
    }
}
