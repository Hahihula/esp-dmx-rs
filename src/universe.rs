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
