<!-- SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0 -->
# rind-hardware: STM32F411 (Emax Tinyhawk)

ELRS-auth costs of rind on an STM32F411 (Cortex-M4F, 100 MHz, 512 KB flash,
128 KB RAM), the MCU in `EMAX_TINYHAWKF4SX1280`. The image is the nRF52840
port's shape: `no_std` + `alloc`, DWT cycle counter, embassy USB CDC-ACM on
an interrupt executor, each `RB:` line flushed before the next timed region.
It is not one of the twelve rind-bench files.

rind is [steelhead99x/rind](https://github.com/steelhead99x/rind)
`d7f03362879a1d263a788dc061a7bc4f9e554e3b` (fork main), not the `rind/`
submodule. `rind/build.rs` selects the portable backend on
`thumbv7em-none-eabihf` ([steelhead99x/rind#154](https://github.com/steelhead99x/rind/pull/154),
the quest in [#313](https://github.com/steelhead99x/rind/pull/313)). The A32
backend does not assemble for this triple. The linked image has
`rind::low::portable::` symbols (`sha256_compress_blocks`, AES, GHASH) and
no `rind::low::arm::` symbols.

Nothing here was flashed. The image replaces the flight firmware. Do not
write it to a Tinyhawk until the board's owner says so.

## What it times

Keys are built before the clock starts. The frame is the quest's 14-byte
auth input, packed as `b"rc1" || direction || counter (u32 LE) || 6 zero
bytes`, with a fixed bench key (`0x42` repeated). It is not a flight key.

| ID | Operation |
|---|---|
| `hmac-sha256/elrs-14B/tag4` | pre-keyed HMAC-SHA256, first 4 bytes of the tag |
| `hmac-sha256/elrs-14B/verify4` | same tag, compared with `constant_time::verify` |
| `chacha20-poly1305/14B/seal` and `open` | 14-byte plaintext, empty AAD, 12-byte nonce |
| `aes-128-gcm/14B/seal` and `open` | same |
| `x25519/agree` | RFC 7748 shared secret from a loaded scalar |
| `hkdf-sha256/expand-32` | HKDF-SHA256 expand of 32 bytes (one SHA-256 block) from the RFC 5869 A.1 PRK |

Known-answer checks run first (RFC 4231 test case 2, RFC 7748 §6.1, RFC 5869
A.1, and the 14-byte AEAD tags). A failed check is an `RB:` line and that
primitive is not timed. The same checks passed on the host against this rind
revision (x86_64 backend). The portable backend is checked when the board runs.

Each result line is the criterion shim's JSON: `cycles.median` and `ns` at
the SYSCLK read back from RCC. At 100 MHz, microseconds = cycles / 100.
That equals `ns / 1000` when the start record's `sysclk_hz` is 100000000.

## Entropy

The STM32F411 has no RNG peripheral. `getrandom` 0.4's custom backend
(`__getrandom_v03_custom`, the symbol the nRF52840 port provides) is
SplitMix64 from a fixed seed, the same generator as the RP2040 port and the
nRF52840 `seeded-rng` image. It is not an entropy source.

The timed paths do not call it. HMAC is pre-keyed, the AEADs take the
caller's nonce, X25519 loads a scalar (`PrivateKey::from_scalar`, not
`generate`), and HKDF expands a loaded PRK. `PrivateKey::generate` and
`RandomizedNonceKey` would draw these bytes and must not be used for keys.
The allocator is the nRF port's: `embedded-alloc`'s `LlffHeap`, 32 KB, with
a high-water mark. flip-link puts the stack below `.data`/`.bss`.

## Clock, pins, USB

Betaflight's `configs/EMAX/EMAX_TINYHAWKF4SX1280/config.h` sets
`FC_TARGET_MCU STM32F411` and `SYSTEM_HSE_MHZ 8`.

| Clock | How |
|---|---|
| SYSCLK 100 MHz | HSE 8 MHz / 8 × 200 / 2, APB1 ÷ 2 (50 MHz), APB2 ÷ 1 |
| USB 48 MHz | PLLI2S, its own M: 8 MHz / 8 × 192 / 4 on Q. One PLL cannot hit both 100 MHz and 48 MHz. Embassy's `Clk48sel::PLLSAI1_Q` is CK48MSEL = 1, which on this chip is PLLI2S Q |
| Flash | embassy sets 3 wait states (its 30 MHz step, the 2.7-3.6 V row at 100 MHz). This image then sets FLASH_ACR PRFTEN, ICEN, and DCEN. Betaflight runs with that accelerator on |

If the crystal does not start, `embassy_stm32::init` waits forever. Hold
BOOT0 and reset: the ROM bootloader is in system memory, not in the 512 KB
this image occupies.

| Pin | Use |
|---|---|
| PA12 | USB D+ |
| PA11 | USB D− |
| PC13 | Betaflight `LED0_PIN`, driven low from boot. The bench does not read it |

No other pin is configured. Motor, SPI, and radio pins stay inputs. VBUS
sensing is off: PA9 is a timer and UART pin on this board, not VBUS.

The CDC device is VID `1209` PID `0001`, the same test IDs as the other
ports. The run starts after the host sends `rind-bench:go\n`. Opening the
port is not enough. Closing it at 1200 baud jumps to the ROM DFU; at 300
baud the firmware resets. A panic or a usage, bus, or memory fault prints
one line and jumps to the ROM. A HardFault jumps without a line.

## Build

From `stm32f411/`, so its `.cargo/config.toml` supplies flip-link and the
getrandom cfg. rustc 1.100.1 and flip-link 0.1.10 produced the sizes below.

```sh
cd stm32f411
cargo build --release --target thumbv7em-none-eabihf
cargo build --release --target thumbv7em-none-eabihf --no-default-features --features hmac
```

`llvm-size -A -d` and `llvm-objcopy -O binary` are the llvm-tools that ship
with that rustc. The raw image is what `dfu-util` writes. `.data` is 296
bytes in every image. `.bss` is the 32 KB heap plus USB buffers.

| Image | Flash image | .text | .rodata | .bss | Image − harness | Outlined `rind::` .text not in the harness |
|---|---:|---:|---:|---:|---:|---:|
| harness (`--no-default-features`) | 45424 | 35300 | 9412 | 37120 | 0 | 0 |
| hmac | 109320 | 93924 | 14688 | 37132 | 63896 | 7178 |
| chacha20poly1305 | 121120 | 102064 | 18352 | 37132 | 75696 | 9424 |
| aes_gcm | 134616 | 115616 | 18292 | 37132 | 89192 | 22250 |
| x25519 | 157344 | 107780 | 48856 | 37132 | 111920 | 11036 |
| hkdf | 113368 | 93676 | 18980 | 37132 | 67944 | 9320 |
| elrs (default, all five) | 234640 | 182172 | 51756 | 37132 | 189216 | 46168 |

The outlined column is demangled `.text` symbols whose names contain
`rind::`, summed where the harness does not have that symbol. LTO inlines
the rest into the bench. `sha256_compress_blocks` is 3454 of the HMAC
figure. `benches::hmac` itself is 12684 and holds the timing loops. The
HMAC image is 63896 bytes above the harness because that feature also
links the criterion shim's `f64` result printer, which the harness never
calls.

The quest's estimate, scaled from the nRF52840 and not yet run on an F411,
was about 10k cycles, about 100 us at 100 MHz, and about 8 KB of flash for
HMAC-SHA256, ±30% because this part's flash wait states differ. 7178 bytes
of outlined rind HMAC-SHA256 is inside that flash band. The cycle count is
not. It is whatever the board prints.

X25519's `.rodata` is the portable backend's tables (39444 bytes above the
harness). The F411 has no crypto accelerator.

## Flash next to Betaflight

Not measured here. The number to take from a Betaflight build of
`EMAX_TINYHAWKF4SX1280` is the linked image size; the range to check is
about 400-480 KB. The part has 512 KB. This firmware is a whole image at
`0x08000000`, not a blob linked beside Betaflight. The HMAC-only bench
image is 109320 bytes and does not fit in the gap left by a 400 KB flight
image. The outlined HMAC code, about 7 KB before inlining into a caller,
is the figure to set next to that gap.

## Flash later, and read the lines

Not until the owner says so.

1. Build the `.bin` with `llvm-objcopy -O binary` (or `arm-none-eabi-objcopy -O binary`) from the ELF.
2. Enter the ROM bootloader: from Betaflight, the CLI `bl` command, or hold the boot button and reset. The device is USB DFU `0483:df11`. From this firmware, closing the CDC port at 1200 baud takes the same path. The 1200-baud jump has not been run on a Tinyhawk; BOOT0 plus reset does not depend on it.
3. Write the image at the start of flash and reset:

```sh
dfu-util -d 0483:df11 -a 0 -s 0x08000000:leave -D rind-bench-stm32f411.bin
```

4. Open the CDC-ACM port (VID `1209`, PID `0001`) and send `rind-bench:go\n`. Lines are `RB:{...}`. The first record is `type:start` and includes `sysclk_hz`, `usb_hz`, `flash_acr`, and the RCC registers. A run whose `sysclk_hz` is not 100000000 or whose `usb_hz` is not 48000000 was not timed at the clock this table assumes.

Closing the port at 300 baud resets the firmware for another run.

## Only the board can answer

- Median cycles, and microseconds at 100 MHz, for every row. The nRF52840 estimate (~10k cycles, ~100 us for pre-keyed HMAC-SHA256 of 14 bytes) is still an estimate.
- That `sysclk_hz` reads back as 100000000 and `usb_hz` as 48000000 on this crystal.
- That USB enumerates on the Tinyhawk's connector, and that the 1200-baud close lands in the ROM DFU.
- The linked size of Betaflight `EMAX_TINYHAWKF4SX1280`.
