# ESP smart home PoC

[![CI](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml)
[![TruffleHog](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml)
[![zizmor](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Conventional Commits](https://img.shields.io/badge/Conventional%20Commits-1.0.0-%23FE5196?logo=conventionalcommits&logoColor=white)](https://www.conventionalcommits.org)

A voice-controlled lamp on the ESP32-S3, written in bare-metal Rust. In the
planned demo, you say “smart home” to wake the controller. A green LED comes
on while it listens for your command. Say “turn on the lamp” and the red lamp
lights up, followed by a spoken confirmation.
The current firmware logs a greeting over USB. A separate
[microphone demo](#run-the-microphone-demo) transcribes speech on the board.

The workspace has these crates:

- `crates/esp-smarthome` is the hardware-independent `no_std` library. It
  builds for the ESP32-S3 and for Linux x86_64, where its tests run.
- `crates/esp-smarthome-hw` drives the microphone, speaker amplifier, and LEDs.
  Its traits and test doubles build on Linux x86_64; its ESP32-S3 drivers build
  only for the chip.
- `crates/esp-smarthome-poc` is the ESP32-S3 firmware.
- `crates/mic-stt-demo` is the ESP32-S3 firmware of the microphone demo.

Speech recognition uses the [`oido-rs`](https://crates.io/crates/oido-rs) crate,
a `no_std` Rust port of the Oído speech-to-text engine.

## Build the first lamp

The controller targets the **Espressif ESP32-S3-DevKitC-1-N32R16V** with
32 MiB flash and 16 MiB PSRAM. The goal is to transcribe free-form English
on the board, let esp-agent handle supported lamp requests, and speak the
result. Start with the [parts list](docs/hardware.md), then follow the
[wiring diagram and pin map](docs/wiring.md). The
[32 MiB speech budget](docs/speech.md) covers the on-device models.

- [Microphone capture][mic] listens for “smart home” while idle, using the
  same [speech recognition][stt] that transcribes the command afterwards.
- The [esp-agent catalog][catalog] names the lamp. A [conversation turn][turn]
  resolves the user's command and calls the [device interface][device].
- The [LED driver][led] switches the lamp. [Speech synthesis][tts] turns the
  outcome into a reply for [speaker playback][speaker].

See [Contributing](CONTRIBUTING.md) to work on a module.

## Use speaker playback in firmware

Before calling `Speaker::play` on the ESP32-S3, link and initialize an Embassy
time driver so the DMA waits can time out. For example, enable the `embassy`
feature of `esp-rtos` and call `esp_rtos::start` as shown in the
[microphone demo startup](crates/mic-stt-demo/src/firmware.rs).
With the default `esp-rtos` timer queue, call `Speaker::play` from an Embassy
task. If you use a different executor, use a time driver and timer queue
compatible with it; the default queue panics when a playback timeout tries to
register a non-Embassy waker.

## Install the tools

Install the Espressif toolchain, the flashing tool, and the standard Rust
toolchain used on regular computers:

```sh
cargo install espup espflash --locked
espup install --toolchain-version 1.97.0.0
rustup toolchain install 1.97 --component clippy,llvm-tools-preview
rustup toolchain install nightly --profile minimal --component rustfmt
```

On Unix, load the Espressif environment in every shell that builds the
firmware:

```sh
. $HOME/export-esp.sh
```

Local recipes also use these tools:

- [just](https://just.systems) for task execution.
- [cargo-nextest](https://nexte.st) for running tests.
- [dprint](https://dprint.dev) 0.56.1 for formatting.
- [cargo-deny](https://embarkstudios.github.io/cargo-deny/) for dependency
  policy.
- [TruffleHog](https://github.com/trufflesecurity/trufflehog) for secret
  scanning.
- [git-cliff](https://git-cliff.org) for changelog generation.
- [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) for coverage.
- [zizmor](https://docs.zizmor.sh) for GitHub Actions auditing.
- [shellcheck](https://www.shellcheck.net) for hook validation.
- curl and shasum to download the speech models.

## Flash the board

Connect an ESP32-S3 over USB, then build, flash, and open the serial monitor:

```sh
just run
```

The firmware logs a greeting and then idles. Reopen the monitor without
flashing with `just monitor`. The log level defaults to `info` and is set by
`ESP_LOG` in `.cargo/esp-config.toml`.

## Run the microphone demo

The demo waits for the phrase “smart home”, then transcribes your next command
on the board and prints it over USB. It runs on the
ESP32-S3-WROOM-1-N16R8 (16 MiB flash) and on the ESP32-S3-DevKitC-1-N32R16V
(32 MiB flash).

It uses only the microphone and the green LED of the
[wiring diagram](docs/wiring.md). Leave GPIO7, GPIO8, GPIO12, and the amplifier
unconnected. The demo reserves GPIO12 and drives it low to keep the amplifier
shut down.

| DevKit pin | Connect to                        |
| ---------- | --------------------------------- |
| 3V3        | INMP441 VDD                       |
| G (GND)    | INMP441 GND and L/R, LED cathode  |
| GPIO4      | INMP441 SCK                       |
| GPIO5      | INMP441 WS                        |
| GPIO6      | INMP441 SD                        |
| GPIO11     | 330 Ω resistor to green LED anode |

Download the speech models once, then flash the board you have and open the
serial monitor:

```sh
. $HOME/export-esp.sh
just download_oido_assets
just run_mic_demo n16r8
just run_mic_demo n32r16v
```

Then talk to it:

1. Wait for `listening for "smart home"`, and say “smart home”.
2. Wait for the green LED to come on, or for `listening for a command (10 s)`.
   The LED lights once the board has recognized “smart home” and the
   microphone records. Words said earlier are lost, because the demo does not
   record while it checks the wake phrase.
3. Say your command. It has to start within 10 s and may last up to 30 s.
4. The LED goes out when you stop speaking, and the transcript follows.

The board transcribes about as fast as the audio lasts: on the N16R8, about
1.0 to 1.2 seconds of work for each second of audio, on both cores. Expect a
wait of a few seconds after “smart home”, and a longer one after a long
command. The `RTF` value in the log is the ratio of processing time to audio
time.

A session looks like this, with the sizes and timings left out:

```text
INFO - PSRAM: <bytes> bytes
INFO - mic peak over 1 s: <peak>
INFO - speech engine ready
INFO - transcribing 1.0 s of audio
INFO - transcribed 1.0 s of audio in <ms> ms (RTF <rtf>)
INFO - self-test transcript: "<text>"
INFO - mic-stt-demo ready
INFO - state: AwaitWake
INFO - listening for "smart home"
INFO - state: ConfirmWake
INFO - transcribing <s> s of audio
INFO - transcribed <s> s of audio in <ms> ms (RTF <rtf>)
INFO - wake transcript: "smart home"
INFO - state: AwaitCommand
INFO - listening for a command (10 s)
INFO - state: HandleCommand
INFO - transcribing <s> s of audio
INFO - transcribed <s> s of audio in <ms> ms (RTF <rtf>)
INFO - command: turn on the lamp
INFO - state: AwaitWake
INFO - listening for "smart home"
```

The speech model knows English only and does not always spell the phrase
right. With synthetic voices it also wrote “smart ham”, “smart he” and
“sm at home”, so the demo accepts two or three adjacent words that differ from
“smarthome” by up to two letters. A single word must be “smarthome”, so that
words such as “smartphone” do not wake it. The model often gets only one half
of the phrase right, as in “it's mark home”, so a transcript of at most four
words also wakes the demo when it holds “smart” or “home”. A longer sentence
that only mentions “home” does not. If the LED stays off, say the phrase
again, more slowly.

Before the speech detector, the demo removes everything below 100 Hz, where
the offset and the rumble of the microphone lie, and it detects speech with
stricter thresholds than the original engine. Without these, the noise of a
room held a recording open until its 3 s limit, so the words that followed a
click or a breath were cut off.

Licensing differs from the rest of the repository:

- The demo links `oido-rs`, which is GPL-3.0-only. The demo firmware as you
  flash or distribute it is therefore licensed under the GPL version 3.
- The speech models are licensed under CC BY-NC-SA 4.0 with Lokutor's terms
  of use, which exclude commercial use without a written license.

## Run common tasks

Chip builds of the demo embed the speech models, so download them once before
running a recipe that builds the whole workspace for the chip, such as
`just build`, `just lint`, `just doc`, or `just check`:

```sh
just download_oido_assets
```

Run `just` to list every recipe.

```sh
just build
just build_s3
just build_host
just release
just test
just coverage
just fmt
just fmt_check
just lint "-- -D warnings"
just doc
just deny
just scan_secrets
just check
```

Recipes with the suffix `_s3` run for the chip, and recipes with the suffix
`_host` run for your computer. `build`, `release`, `lint`, and `doc` run both.

`just check` is the local quality gate. It verifies formatting, runs Clippy
and builds documentation with warnings denied for both targets, checks the
dependency policy, and runs the tests.

`just test` runs the tests on your computer with cargo-nextest, followed by
the documentation tests of the libraries with `esp-smarthome-hw/mock` enabled.
The first argument of `just test` is passed to nextest; the optional second one
is passed to the documentation test command:

```sh
just test "-E 'test(greeting)'"
just test "--release" "--release"
```

`just coverage` writes an LCOV report of the tests to `lcov.info`.

## Enable the Git hooks

Install the tracked pre-commit hook with:

```sh
just setup_githooks
```

The hook scans staged files for secrets, checks formatting, runs Clippy, and
checks dependencies with cargo-deny.

## Update the changelog

Commits follow the
[Conventional Commits](https://www.conventionalcommits.org) specification.
Preview or generate release notes with:

```sh
just changelog_preview 0.1.0
just changelog 0.1.0
```

Review and commit `CHANGELOG.md` before publishing.

## Run continuous integration

GitHub Actions provides:

- An ESP32-S3 job that builds, lints, and documents the firmware and the
  libraries.
- A Linux x86_64 job that builds, tests, and lints the computer targets, and
  documents the libraries.
- Formatting and dependency-policy checks.
- TruffleHog secret scanning.
- zizmor workflow-security auditing.

CI does not run the firmware on hardware.

## License

This repository is licensed under the [MIT License](LICENSE). The microphone
demo links [`oido-rs`](https://crates.io/crates/oido-rs), which is licensed
under the [GNU GPL version 3](https://www.gnu.org/licenses/gpl-3.0.html), so
the demo firmware is too. See [Run the microphone demo](#run-the-microphone-demo).

[mic]: https://github.com/veeso/esp-smarthome-poc/issues/2
[speaker]: https://github.com/veeso/esp-smarthome-poc/issues/3
[stt]: https://github.com/veeso/esp-smarthome-poc/issues/4
[tts]: https://github.com/veeso/esp-smarthome-poc/issues/5
[device]: https://github.com/veeso/esp-smarthome-poc/issues/6
[led]: https://github.com/veeso/esp-smarthome-poc/issues/7
[catalog]: https://github.com/veeso/esp-smarthome-poc/issues/8
[turn]: https://github.com/veeso/esp-smarthome-poc/issues/9
