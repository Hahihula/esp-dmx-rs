# esp-dmx: DMX512 output for esp-hal

A small `no_std` Rust library that sends DMX512 from an ESP32 UART into an
RS-485 transceiver (MAX485), plus example firmware that controls a moving head
over **Bluetooth LE** or **Wi-Fi (web page)** from an ESP32-C3 SuperMini.

Tested with the fixture sold as:

> **U'King 120W LED Beam Moving Head Light RGB Color Mixing 8 Patterns DMX
> Effect Light Rotating Stage Light for DJ Show Party KTV**

(that's the listing title; its 12-channel DMX mode is described in
[`src/fixtures/uking_beam_12ch.rs`](src/fixtures/uking_beam_12ch.rs)).

Built on ideas from
[eerosahlberg/ESP32-DMX-Control](https://github.com/eerosahlberg/ESP32-DMX-Control)
(UART to RS-485 wiring) and
[Hahihula/esp-ble-gatt-example](https://github.com/Hahihula/esp-ble-gatt-example)
(BLE GATT server); Wi-Fi credentials are handled by
[esp-nostd-provisioning](https://github.com/Hahihula/esp-nostd-provisioning).

## Layout

```text
src/                         the library (reusable, no radio dependencies)
  lib.rs                     crate docs, re-exports
  universe.rs                Universe: 512 shared channel values
  output.rs                  DmxOutput: UART TX -> break, MAB, start code, slots
  fixture.rs                 Fixture / Channel: a fixture's channel layout
  fixtures/uking_beam_12ch.rs  the U'King 120W beam moving head, 12-channel mode
examples/                    firmware for the ESP32-C3 SuperMini + MAX485
  common/mod.rs              board pins, fixture choice, DMX address, DMX task
  ble.rs                     control over BLE (web/ble.html)
  wifi.rs                    Wi-Fi provisioning + web page served by the ESP
  test_pattern.rs            no radio: light on, pan sweeping (hardware check)
web/
  ble.html                   Web Bluetooth control page for examples/ble.rs
  wifi.html                  page served by examples/wifi.rs (built into the firmware)
```

## Wiring (ESP32-C3 SuperMini + bare MAX485CPA DIP-8)

```
ESP32-C3 SuperMini          MAX485CPA (DIP-8, notch up)         XLR 3-pin
------------------          ---------------------------         ---------
                              1 RO   -- not connected
GPIO5  ----------+-------->   2 /RE
                 +-------->   3 DE
GPIO4 (UART1 TX) -------->    4 DI
GND    ---------------+--->   5 GND  ----------------------->   Pin 1 (GND/shield)
                      |       6 A    ----------------------->   Pin 3 (Data+)
                      |       7 B    ----------------------->   Pin 2 (Data-)
5V     ------------------->   8 VCC  (+100nF cap from pin 8 to pin 5, close to chip)
```

- **MAX485CPA is a 5 V part (4.75-5.25 V).** Power pin 8 from the SuperMini
  `5V` pin, *not* `3.3`. Its DI/DE/RE inputs accept 3.3 V logic (VIH = 2.0 V),
  so the ESP pins drive it directly. RO would output 5 V, so it stays unconnected.
- DE (pin 3) and /RE (pin 2) are tied together and driven HIGH by GPIO5
  (driver on, receiver off). Alternatively tie both straight to 5 V.
- Ground must be shared: ESP GND, MAX485 pin 5 and XLR pin 1.
- DMX controllers output on a **female** XLR; the light's DMX IN is male.
- A 120 Ω resistor across A/B at the end of the line is good practice; one
  short cable usually works without.
- If nothing happens, try swapping A and B.

The SuperMini's blue LED (GPIO8) blinks about once a second while DMX frames
are going out.

## Running the examples

Set the fixture to **12-channel DMX mode, address 001** (or change
`DMX_ADDRESS` in [`examples/common/mod.rs`](examples/common/mod.rs)).
All channels start at 0, so the head is dark until you raise **Dimmer**.

### `test_pattern`: is the hardware OK?

```bash
cargo run --release --example test_pattern
```

The head turns white and pans slowly back and forth. No phone, no radio.

### `ble`: control from a browser over Bluetooth

```bash
cargo run --release --example ble
```

Open [`web/ble.html`](web/ble.html) in Chrome/Edge (Web Bluetooth needs HTTPS
or `localhost`, e.g. `python3 -m http.server` in `web/`), click Connect, pick
"ESP-DMX", move the sliders.

### `wifi`: control from any browser on your network

```bash
cargo run --release --example wifi
```

1. First boot: the serial monitor lists nearby networks. Pick one and type
   the password; the ESP verifies it by connecting and saves it to flash.
2. The log prints `[http] open http://<ip>/`. Open that address on a phone or
   computer on the same network.
3. Later boots connect automatically. To change networks, hold the **BOOT**
   button for 3 s while powering up.

HTTP API (handy for scripts):

```bash
curl http://<ip>/api/state
```

```bash
curl -X POST -d '0,0,128,0,0,0,0,255' http://<ip>/api/channels
```

`POST /api/channels` sets the fixture's leading channels; the body is
comma-separated values 0-255, the first one is fixture channel 1.

## Using the library in another project

```toml
[dependencies]
esp-dmx = { git = "...", default-features = false, features = ["esp32c3"] }
```

```rust
use esp_dmx::{DmxConfig, DmxOutput, Universe, fixtures::UKING_BEAM_12CH};

static UNIVERSE: Universe = Universe::new();

// in main:
let dmx = DmxOutput::new(peripherals.UART1, peripherals.GPIO4, DmxConfig::default())?
    .with_enable_pin(peripherals.GPIO5);
UKING_BEAM_12CH.apply_defaults(&UNIVERSE, 1);
spawner.spawn(dmx_task(dmx).unwrap());

// anywhere (other tasks, handlers):
UNIVERSE.set(8, 255); // channel 8 = dimmer at address 1

#[embassy_executor::task]
async fn dmx_task(mut dmx: DmxOutput<'static>) {
    dmx.run(&UNIVERSE).await
}
```

- `Universe` addresses channels the DMX way, 1-512. Several fixtures at
  different addresses can share one universe. Out-of-range writes are not
  errors but are reported: `set` returns `bool`, `write`/`read`/
  `apply_defaults` return how many channels they touched. Use
  `const _: () = assert!(FIXTURE.fits_at(ADDRESS));` to catch a bad address
  at compile time.
- `DmxOutput` sends a full 512-slot frame (~40 Hz) by default. Many cheap
  fixtures ignore short frames. `DmxConfig` changes the slot count, break,
  mark-after-break and gap between frames.
- Add a fixture by copying `src/fixtures/uking_beam_12ch.rs` and filling in the
  channel table from its manual. `Fixture::write_json` gives a UI everything it
  needs (that's how `web/wifi.html` builds its sliders).

Features:

| Feature | What it does |
|---|---|
| `esp32c3` (default), `esp32`, `esp32c2`, `esp32c6`, `esp32h2`, `esp32s2`, `esp32s3` | chip selection; each enables `hal` |
| `hal` | `DmxOutput` (needs esp-hal 1.2 `unstable`, embassy-time, an Embassy executor) |
| `log` (default) | warnings via the `log` crate |

Without any chip feature the crate is just `Universe` + `Fixture` (only
`critical-section`), e.g. for a host-side tool or tests. Only the ESP32-C3 is
tested on hardware.

### Timing

DMX512 only sets *minimum* times (break ≥ 88 µs, mark-after-break ≥ 8 µs,
1204 µs break to break) and allows up to a second for each. `DmxOutput`
busy-waits the break (96 µs) and mark-after-break (20 µs), so they are never
shorter than configured; Wi-Fi/BLE interrupts can only make them, or the gaps
between slots, longer, which receivers accept. If a fixture is unusually
picky, run the DMX task on a higher-priority executor and check the TX pin
with an oscilloscope (trigger on a low pulse longer than 88 µs).

### Tests

The `Universe` and `Fixture` logic (bounds, JSON output and escaping) has
unit tests that run on your computer, no hardware needed:

```bash
cargo test-host
```

(an alias in `.cargo/config.toml` for `cargo test --lib --no-default-features
--target aarch64-apple-darwin`; change the triple on non-Apple-Silicon hosts).

## The fixture's 12-channel map

From the fixture's printed manual ("12 Channel" table):

| Ch | Feature | Values |
|----|---------|--------|
| 1  | Pan | 0-255 |
| 2  | Pan fine | 0-255 |
| 3  | Tilt | 0-255 |
| 4  | Tilt fine | 0-255 |
| 5  | Color | 0-9 white, 10-19 red, 20-29 yellow, 30-39 blue, 40-49 green, 50-59 orange, 60-69 pink, 70-79 light blue, 80-139 two-color mixes, 140-255 auto change (slow→fast) |
| 6  | Gobo | 0-7 open, 8-63 fixed gobo, 64-127 shaking gobo, 128-255 auto change (slow→fast) |
| 7  | Strobe | 0-255 |
| 8  | Dimmer | 0-255 |
| 9  | Motor speed (pan/tilt) | 0-255, fast→slow |
| 10 | Auto mode | **0-59 = DMX control** (keep it here), 60-159 auto programs, 160-255 sound programs |
| 11 | Reset | hold 250-255 for ~5 s to reset; anything else = normal |
| 12 | Light strips | 5-109 fixed color, 110-255 auto color cycling |

- **Channel 10 gates everything else.** Above 59 the head ignores channels
  1-9/12 and runs its built-in programs.
- **Channel 11 is a reset trigger**, not a parameter. Don't park it above 250.
- Despite "RGB Color Mixing" in the listing, color is one preset channel.

## DMX in one paragraph

A DMX universe is 512 one-byte channels sent repeatedly (~40 times a second)
as one serial frame at 250 kbaud 8N2: a **break** (line low ≥ 88 µs), a
**mark-after-break** (high ≥ 12 µs), a **start code** (0x00), then the
channel bytes. A fixture reads a fixed number of consecutive channels starting
at the **address** set in its menu.

## Troubleshooting

1. Flash `test_pattern`. LED blinking and `[dmx] N frames` in the log means
   the firmware is sending.
2. Fixture menu: DMX mode, 12 channels, address 001, auto/sound mode off.
3. Measure: MAX485 pin 8 to 5 ≈ 5 V; pins 2/3 ≈ 3.3 V; pin 4 ≈ 3.3 V idle.
4. Swap A/B (XLR pins 2 and 3).
5. Switching between examples: check the boot log says which one is running
   (`TEST PATTERN`, `[adv] advertising`, or `[wifi] ...`).
