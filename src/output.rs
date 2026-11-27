use embassy_time::{Duration, Timer};
use esp_hal::{
    Async,
    delay::Delay,
    gpio::{Level, Output, OutputConfig, OutputPin, interconnect::PeripheralOutput},
    uart::{self, ConfigError, DataBits, Parity, StopBits, TxError, UartTx},
};

use crate::{UNIVERSE_SIZE, Universe};

/// DMX512 line rate: 250 kbaud, 8 data bits, no parity, 2 stop bits.
pub const DMX_BAUD: u32 = 250_000;

/// Frame timing of a [`DmxOutput`].
#[derive(Debug, Clone, Copy)]
pub struct DmxConfig {
    /// Slots sent per frame, `1..=512`. Default 512: many cheap fixtures
    /// ignore short frames, and a full universe works with any fixture address.
    pub slots: usize,
    /// Break length in bit times (4 µs each). Default 24 = 96 µs (spec: ≥ 88 µs).
    pub break_bits: u32,
    /// Mark-after-break. Default 20 µs (spec: ≥ 12 µs).
    pub mark_after_break: Duration,
    /// Idle time after each frame. Default 2 ms, which gives ~40 Hz with 512
    /// slots (a full frame is ~22.7 ms on the wire).
    pub frame_gap: Duration,
}

impl Default for DmxConfig {
    fn default() -> Self {
        Self {
            slots: UNIVERSE_SIZE,
            break_bits: 24,
            mark_after_break: Duration::from_micros(20),
            frame_gap: Duration::from_millis(2),
        }
    }
}

/// A DMX512 transmitter on a UART TX pin.
///
/// Wire the TX pin to the transceiver's DI input. If the transceiver's
/// driver-enable (DE, usually tied to /RE) is on a GPIO, pass it with
/// [`with_enable_pin`](Self::with_enable_pin); it is held high for as long as
/// the `DmxOutput` lives.
pub struct DmxOutput<'d> {
    tx: UartTx<'d, Async>,
    _enable: Option<Output<'d>>,
    config: DmxConfig,
    frame: [u8; 1 + UNIVERSE_SIZE],
}

impl<'d> DmxOutput<'d> {
    /// Configure `uart` for DMX (250k 8N2) with TX on `tx_pin`.
    pub fn new(
        uart: impl uart::Instance + 'd,
        tx_pin: impl PeripheralOutput<'d>,
        mut config: DmxConfig,
    ) -> Result<Self, ConfigError> {
        config.slots = config.slots.clamp(1, UNIVERSE_SIZE);
        let uart_config = uart::Config::default()
            .with_baudrate(DMX_BAUD)
            .with_data_bits(DataBits::_8)
            .with_parity(Parity::None)
            .with_stop_bits(StopBits::_2);
        let tx = UartTx::new(uart, uart_config)?.with_tx(tx_pin).into_async();
        Ok(Self {
            tx,
            _enable: None,
            config,
            frame: [0; 1 + UNIVERSE_SIZE],
        })
    }

    /// Drive the transceiver's DE (and /RE) pin high: transmit only.
    pub fn with_enable_pin(mut self, pin: impl OutputPin + 'd) -> Self {
        self._enable = Some(Output::new(pin, Level::High, OutputConfig::default()));
        self
    }

    /// The frame timing in use.
    pub fn config(&self) -> &DmxConfig {
        &self.config
    }

    /// Send one frame with start code 0 and `slots` (at most 512).
    pub async fn send(&mut self, slots: &[u8]) -> Result<(), TxError> {
        let n = slots.len().min(UNIVERSE_SIZE);
        self.frame[0] = 0x00;
        self.frame[1..=n].copy_from_slice(&slots[..n]);
        transmit(&mut self.tx, &self.frame[..=n], &self.config).await
    }

    /// Send one frame with the first [`DmxConfig::slots`] channels of `universe`.
    pub async fn send_universe(&mut self, universe: &Universe) -> Result<(), TxError> {
        let n = self.config.slots;
        self.frame[0] = 0x00;
        universe.read(1, &mut self.frame[1..=n]);
        transmit(&mut self.tx, &self.frame[..=n], &self.config).await
    }

    /// Send `universe` forever at the configured refresh rate.
    pub async fn run(&mut self, universe: &Universe) -> ! {
        self.run_with(universe, |_, _| {}).await
    }

    /// Like [`run`](Self::run), calling `on_frame(frame_count, slots)` after
    /// every frame (for a status LED, logging, ...). `slots[0]` is channel 1.
    pub async fn run_with(
        &mut self,
        universe: &Universe,
        mut on_frame: impl FnMut(u32, &[u8]),
    ) -> ! {
        let mut count: u32 = 0;
        loop {
            if let Err(_e) = self.send_universe(universe).await {
                #[cfg(feature = "log")]
                log::warn!("[dmx] send error: {:?}", _e);
            }
            count = count.wrapping_add(1);
            on_frame(count, &self.frame[1..=self.config.slots]);
            Timer::after(self.config.frame_gap).await;
        }
    }
}

/// BREAK, MARK-AFTER-BREAK, then `frame` (start code + slots).
async fn transmit(
    tx: &mut UartTx<'_, Async>,
    frame: &[u8],
    config: &DmxConfig,
) -> Result<(), TxError> {
    // Break and mark-after-break are busy-waited (~116 µs together, negligible
    // next to the ~23 ms frame) so they never come out shorter than configured
    // because of executor latency. See "Timing" in the crate docs.
    tx.send_break(config.break_bits);
    Delay::new().delay_micros(config.mark_after_break.as_micros() as u32);

    // `write_async` only queues what fits in the 128-byte FIFO.
    let mut sent = 0;
    while sent < frame.len() {
        sent += tx.write_async(&frame[sent..]).await?;
    }
    // The last stop bit must be on the wire before the next break.
    tx.flush_async().await
}
