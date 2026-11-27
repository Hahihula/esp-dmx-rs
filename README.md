# ESP32-C3 BLE -> DMX512 bridge

Controls a 12-channel DMX moving-head light (tested against the U`King 120W
RGBW beam moving head family) from a phone/browser over BLE, using the
ESP32-C3 as a BLE-to-DMX gateway. Built as an extension of two projects:

- Wiring/UART-to-RS485 approach from [eerosahlberg/ESP32-DMX-Control](https://github.com/eerosahlberg/ESP32-DMX-Control)
  (Arduino/C++, WiFi control) — here reimplemented for DMX-out only, driven
  over UART1 in `no_std` Rust.
- BLE GATT server structure from [Hahihula/esp-ble-gatt-example](https://github.com/Hahihula/esp-ble-gatt-example)
  — the single `led: u8` characteristic is replaced with a 12-byte `channels`
  characteristic.

## 1. What "12 channels" means in DMX512

A DMX universe is 512 one-byte "channel" slots sent out repeatedly (~every
20-30 ms) as one serial frame. A fixture doesn't use all 512 — you set a
**start address** on the fixture (via its menu), and it then reads a fixed
number of *consecutive* channels starting there. "12 channels" means: from
your configured start address, the fixture looks at 12 consecutive bytes and
interprets each one as a specific function (pan, tilt, color, etc.) — the
*channel mode* just picks which 12-byte "recipe" it uses.

The frame itself is: a **break** (line held low >=88us) + **mark-after-break**
(>=12us high) + a **start code** byte (0x00 for standard dimmer data) +
up to 512 data bytes, at 250,000 baud, 8 data bits, no parity, 2 stop bits.

## 2. Channel map

Confirmed from the fixture's own printed manual ("12 Channel" table):

| Ch | Feature | Values |
|----|---------|--------|
| 1  | Pan (horizontal) | 0-255 |
| 2  | Pan fine-tune | 0-255 |
| 3  | Tilt (vertical) | 0-255 |
| 4  | Tilt fine-tune | 0-255 |
| 5  | Color | 0-9 White, 10-19 Red, 20-29 Yellow, 30-39 Blue, 40-49 Green, 50-59 Orange, 60-69 Pink, 70-79 Light Blue, 80-89 Pink+LightBlue, 90-99 Orange+Pink, 100-109 Green+Orange, 110-119 Blue+Green, 120-129 Yellow+Blue, 130-139 Red+Yellow, 140-255 auto color-change (slow→fast) |
| 6  | Gobo | 0-7 White (open), 8-63 fixed gobo, 64-127 shaking gobo, 128-255 auto pattern-change (slow→fast) |
| 7  | Strobe | 0-255 |
| 8  | Dimming | 0-255 |
| 9  | Motor speed (pan/tilt) | 0-255, fast→slow |
| 10 | Automatic mode | **0-59 = manual/DMX control of channels 1-9 & 12** (this is the value you want for normal DMX use), 60-84 auto mode 3, 85-109 auto mode 2, 110-134 auto mode 1, 135-159 auto mode 0, 160-184 voice mode 3, 185-209 voice mode 2, 210-234 voice mode 1, 235-255 voice mode 0 |
| 11 | Reset | hold 250-255 for ~5s to trigger a reset; any other value = normal operation |
| 12 | Light strips (base/ring LEDs, if fitted) | 5-109 fixed color selection, 110-255 auto color cycling |

Two things to keep in mind because of this specific layout:
- **Channel 10 gates everything else.** If it drifts above 59, the fixture
  ignores your channels 1-9/12 values and runs an internal auto/voice
  program instead. All-zero-on-boot (this firmware's default) lands in
  0-59, so DMX control is active from power-up.
- **Channel 11 is a reset trigger, not a normal parameter** — the firmware
  defaults it to 0, and the web UI should be used carefully with that
  slider (don't park it above 250 for several seconds unless you mean to
  reset the fixture).
- There's no separate RGB mixing here — color is one preset-index channel,
  not three 0-255 channels — despite the "RGB Color Mixing" wording in the
  listing title.

`web/index.html` and `main.rs`'s comments use this map — indices are
0-based (`channels[0]` = DMX channel 1 = Pan, ... `channels[11]` = DMX
channel 12 = Light strips).

## 3. Wiring

```
ESP32-C3                      RS485 module (ANMBEST/MAX485-style)
---------                     -----------------------------------
GPIO4  (UART1 TX)  --------->  DI
GPIO5              --------->  DE  \_ tie together on most of these
                    --------->  RE  /  boards, or wire both to GPIO5
3V3 or 5V*         --------->  VCC
GND                --------->  GND
                                RO   -- leave unconnected (TX only)

RS485 module                  DMX512 3-pin XLR (to light's DMX IN)
-------------                 -------------------------------------
A / D+             --------->  Pin 3 (Data+)
B / D-             --------->  Pin 2 (Data-)
GND                --------->  Pin 1 (shield/ground)
```

\* The listing advertises Arduino *and* Raspberry Pi compatibility, which
usually means the logic pins tolerate 3.3V, but double-check your module's
datasheet/silkscreen before connecting it directly to the ESP32-C3's 3.3V
GPIOs — if in doubt, power VCC from 5V but confirm DI/DE/RE are 3.3V-tolerant
inputs (most MAX485-based boards are).

If colors/movement come out garbled or nothing happens, try swapping A/B —
polarity labeling isn't fully standardized across cheap boards.

DE and RE are tied high permanently in this firmware because the ESP32 only
ever *sends* DMX — it never needs to read the bus.

## 4. Firmware notes

- `dmx_task` (in `main.rs`) owns UART1 and continuously frames the shared
  12-byte channel buffer into a DMX512 packet at ~40 Hz using
  `Uart::send_break_async` for the break condition. This method requires
  the `unstable` esp-hal feature (already enabled in `Cargo.toml`) and was
  confirmed present in esp-hal 1.2.x docs — if your toolchain resolves to an
  older 1.1.x that lacks it, bump the `esp-hal` version requirement and run
  `cargo update`.
- The BLE `channels` characteristic accepts a 12-byte write; a short write
  only updates the leading channels.
- All channels default to 0 on boot (dimmer channel = 0, i.e. blacked out)
  so the light doesn't do anything unexpected before you connect.

## 5. Build & flash

```
cargo build --release
cargo run
```

Then open `web/index.html` over HTTPS (see the original BLE example's
Caddy-based local server instructions, or GitHub Pages) in Chrome/Edge,
connect to "ESP-DMX", and move the sliders.

## 6. Things worth double-checking before you rely on this

- **Break timing**: 24 bit-times at 250,000 baud gives ~96us, comfortably
  over the 88us spec minimum, but verify with a logic analyzer/scope if one
  is handy — some cheap DMX receiver chips are pickier than others.
- **`[u8; 12]` as a GATT characteristic type**: trouble-host's `#[gatt_service]`
  macro is used here with a fixed-size byte array; if it doesn't compile
  against the trouble-host version you land on, the write handler already
  processes raw bytes generically, so switching the declared type (or
  splitting into per-channel `u8` characteristics like the original LED
  example) is a small change.
- **DE/RE pin naming**: some RS485 breakout boards label these differently
  or already tie them together internally with only one exposed enable pin
  — check your specific module's silkscreen.
