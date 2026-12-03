# ESP smart home PoC

[![CI](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml)
[![TruffleHog](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml)
[![zizmor](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Conventional Commits](https://img.shields.io/badge/Conventional%20Commits-1.0.0-%23FE5196?logo=conventionalcommits&logoColor=white)](https://www.conventionalcommits.org)

A voice-controlled lamp on the ESP32-S3, written in bare-metal Rust. In the
planned demo, you say “smart home” to wake the controller. A green LED comes
on while it listens for your command. Say “turn on the red lamp” and it
lights up, followed by a spoken confirmation.
The current firmware listens for “smart home”, logs the next command over USB,
and speaks a reply. Two lamps respond to spoken commands. A separate
[microphone demo](#run-the-microphone-demo) transcribes speech on the board,
and a [speaker demo](#run-the-speaker-demo) speaks built-in phrases.

The workspace has these crates:

- `crates/esp-smarthome` is the hardware-independent `no_std` library. It
  builds for the ESP32-S3 and for Linux x86_64, where its tests run.
- `crates/esp-smarthome-hw` drives the microphone, speaker amplifier, and LEDs.
  Its traits and test doubles build on Linux x86_64; its ESP32-S3 drivers build
  only for the chip.
- `crates/esp-smarthome-poc` is the ESP32-S3 firmware, which runs the
  controller services.
- `crates/esp-smarthome-speech` provides the Oído decoder, capture settings,
  heaps, and second-core worker shared by both microphone firmwares.
- `crates/mic-stt-demo` is the ESP32-S3 firmware of the microphone demo.
- `crates/picotts` contains the `no_std` bindings to the PicoTTS
  text-to-speech engine. It builds for the ESP32-S3 and for regular computers, where its tests
  run.
- `crates/speaker-tts-demo` is the ESP32-S3 firmware of the speaker demo.

Speech recognition uses the [`oido-rs`](https://crates.io/crates/oido-rs) crate,
a `no_std` Rust port of the Oído speech-to-text engine. Speech synthesis uses
PicoTTS, a C engine, through `crates/picotts`. Its sources and voices come from
the [esp-picotts](https://github.com/DiUS/esp-picotts) git submodule in
`third_party/esp-picotts`.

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

Clone the repository together with its PicoTTS submodule:

```sh
git clone --recurse-submodules https://github.com/veeso/esp-smarthome-poc.git
```

In an existing clone, fetch the submodule instead:

```sh
git submodule update --init
```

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
- A C compiler for your computer, which builds PicoTTS for the tests.

## Flash the board

Connect an ESP32-S3 over USB, with the microphone, the amplifier and speaker,
and the green and red LEDs of the [wiring diagram](docs/wiring.md). The
controller runs on the ESP32-S3-DevKitC-1-N32R16V only. Fetch the PicoTTS
submodule and install `esp-agent-pack` with
`cargo install --locked esp-agent-pack --version 0.4.0`. Then flash the
board and open the serial monitor:

```sh
. $HOME/export-esp.sh
git submodule update --init
just run
```

The speech models and the potion-base-2M model make up most of the data the
controller needs, so they live in their own flash partitions and not in the
firmware image. `just run` downloads the Oído models, writes them to the
`oido_am` and `oido_lm` partitions, packs the potion-base-2M model with
`esp-agent-pack`, writes it to the `model` partition, and then flashes the
firmware with the controller partition table. The firmware maps the Oído
partitions in place and reads them like memory. `just flash_oido_models`
rewrites only the speech models, and `just flash_agent_model` rewrites only
the command model.

| Partition | Offset      | Size   | Contents                    |
| --------- | ----------- | ------ | --------------------------- |
| nvs       | `0x9000`    | 24 KiB | Non-volatile storage        |
| phy_init  | `0xF000`    | 4 KiB  | Radio calibration data      |
| factory   | `0x10000`   | ~4 MiB | The controller firmware     |
| oido_am   | `0x400000`  | 6 MiB  | Oído acoustic model         |
| oido_lm   | `0xA00000`  | 2 MiB  | Oído language model         |
| model     | `0x1000000` | 8 MiB  | Packed potion-base-2M model |

Then talk to it:

1. Wait for `listening for "smart home"`, and say “smart home”.
2. Wait for the green LED to come on, and say a command, such as “turn on the
   red lamp”. It has to start within 10 s and may last up to 30 s.
3. The log shows the transcript and the `request:` line of the command
   processor, then the speaker reads the reply aloud. The LED goes out once
   the reply has played and the amplifier has shut down, and the next command
   needs a fresh “smart home”.

The controller knows two lamps. The red lamp is the red LED, which is
independent of the green indicator. The blue lamp has no hardware yet, so
switching it changes nothing on the board and reports success. A command that
names no lamp, such as “turn on the lamp”, gets a question back: “Which lamp,
the red lamp or the blue lamp?”. The LED stays on, and you answer without
saying “smart home”.

Say “set a timer for five minutes” or “start a five-minute timer” to start a
timer. Use a whole number from 1 to 99 followed by seconds, minutes or hours.
The transcript can contain the number as words or digits.
Up to four timers run at once. Say “cancel the five-minute timer” to
cancel one by its duration, even after part of the time has passed. When a
timer runs out, the controller says “Your five-minute timer has elapsed” as
soon as it is idle. A timer that runs out during a conversation is announced
once the conversation ends. If the announcement queue fills, each expiration
waiting to enter the queue keeps its timer slot until space opens.

The microphone, wake phrase and transcription work as in the
[microphone demo](#run-the-microphone-demo). Speech uses the PicoTTS voice of
the [speaker demo](#run-the-speaker-demo). Timer commands go directly to the
timer service, which starts a task for each timer and confirms each start or
cancellation. Other transcripts go to esp-agent with the potion-base-2M model.

Reopen the monitor without flashing with `just monitor`. The log level
defaults to `info` and is set by `ESP_LOG` in `.cargo/esp-config.toml`.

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

Flash the board you have and open the serial monitor. The recipe downloads the
speech models, which the demo embeds in its firmware:

```sh
. $HOME/export-esp.sh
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

## Run the speaker demo

The demo speaks four built-in phrases through the amplifier with PicoTTS, one
after another, forever:

1. “Hello. I am your smart home.”
2. “The lamp is on.”
3. “The lamp is off.”
4. “Sorry, I did not understand that.”

It synthesizes each phrase on the board, plays it, and rests for 3 s. The
amplifier is on only during playback. The speech plays at half amplitude, to
keep the first tests of the wiring quiet. The demo runs on the
ESP32-S3-WROOM-1-N16R8 (16 MiB flash) and on the ESP32-S3-DevKitC-1-N32R16V
(32 MiB flash). It builds, but has not been tested on hardware yet.

It uses only the amplifier and the speaker of the
[wiring diagram](docs/wiring.md), and does not need 3V3. A microphone that is
already wired may stay connected. The demo plays through the speaker driver of
`esp-smarthome-hw`, which also claims GPIO6 for the microphone and leaves it
idle.

| DevKit pin | Connect to                                        |
| ---------- | ------------------------------------------------- |
| 5V         | MAX98357A VIN                                     |
| G (GND)    | MAX98357A GND                                     |
| GPIO4      | MAX98357A BCLK                                    |
| GPIO5      | MAX98357A LRC                                     |
| GPIO7      | MAX98357A DIN                                     |
| GPIO12     | MAX98357A SD/MODE, with 10 kΩ from SD/MODE to GND |

Unplug USB while fitting jumpers. Use the DevKit's USB port as the sole
supply. Connect the speaker across the amplifier's OUT+ and OUT− terminals,
and keep both leads isolated from ground. Leave GAIN at its factory setting.
Before using an amplifier board other than the Adafruit #3006, check the
[amplifier shutdown circuit](docs/wiring.md#connect-the-board).

Flash the board you have and open the serial monitor. The speaker demo needs
the PicoTTS submodule, but no speech models:

```sh
. $HOME/export-esp.sh
git submodule update --init
just run_speaker_demo n16r8
just run_speaker_demo n32r16v
```

The log should read like this, with the sizes and timings left out:

```text
INFO - PSRAM: <bytes> bytes
INFO - speech synthesis ready
INFO - speaker-tts-demo ready
INFO - synthesizing "Hello. I am your smart home."
INFO - synthesized <s> s of speech in <ms> ms (RTF <rtf>)
INFO - pausing 3 s
INFO - synthesizing "The lamp is on."
INFO - synthesized <s> s of speech in <ms> ms (RTF <rtf>)
INFO - pausing 3 s
```

The `RTF` value is the ratio of processing time to audio time.

The PicoTTS engine and its voices are licensed under the
[Apache License 2.0](crates/picotts/LICENSE), and so is `crates/picotts`. Its
[NOTICE](crates/picotts/NOTICE) lists the copyright holders and the changes to
the PicoTTS sources. The demo firmware contains the engine and the US English
voice.

## Run common tasks

Every build of the whole workspace compiles PicoTTS, so fetch its submodule
first with `git submodule update --init`.

The chip recipes download the Oído models, because the microphone demo embeds
them, and pack the potion-base-2M model. Host builds and tests embed the
potion-base-2M embedding model, which `just download_agent_model` fetches and
the host recipes run automatically.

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

`just test` uses Python 3 to check the controller flash commands against the
partition table. It downloads the pinned speech models for the integrity tests,
runs the host tests with cargo-nextest, and runs the library documentation tests
with `esp-smarthome-hw/mock` enabled.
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

This repository is licensed under the [MIT License](LICENSE), except for
`crates/picotts`, which is licensed under the
[Apache License 2.0](crates/picotts/LICENSE), with the attributions in its
[NOTICE](crates/picotts/NOTICE).

The controller firmware and the microphone demo link
[`oido-rs`](https://crates.io/crates/oido-rs), which is licensed under the
[GNU GPL version 3](https://www.gnu.org/licenses/gpl-3.0.html), so both
firmwares as you flash or distribute them are too. Both embed the speech
models, which are licensed under CC BY-NC-SA 4.0 with Lokutor's terms of use,
which exclude commercial use without a written license. See
[Run the microphone demo](#run-the-microphone-demo).

The controller firmware and the speaker demo firmware contain the PicoTTS engine
and voice from the `third_party/esp-picotts` submodule, which are licensed under
the Apache License 2.0. See [Run the speaker demo](#run-the-speaker-demo).

[mic]: https://github.com/veeso/esp-smarthome-poc/issues/2
[speaker]: https://github.com/veeso/esp-smarthome-poc/issues/3
[stt]: https://github.com/veeso/esp-smarthome-poc/issues/4
[tts]: https://github.com/veeso/esp-smarthome-poc/issues/5
[device]: https://github.com/veeso/esp-smarthome-poc/issues/6
[led]: https://github.com/veeso/esp-smarthome-poc/issues/7
[catalog]: https://github.com/veeso/esp-smarthome-poc/issues/8
[turn]: https://github.com/veeso/esp-smarthome-poc/issues/21
