# ESP smart home PoC

[![CI](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/ci.yml)
[![TruffleHog](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/trufflehog.yml)
[![zizmor](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml/badge.svg)](https://github.com/veeso/esp-smarthome-poc/actions/workflows/zizmor.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Conventional Commits](https://img.shields.io/badge/Conventional%20Commits-1.0.0-%23FE5196?logo=conventionalcommits&logoColor=white)](https://www.conventionalcommits.org)

Say **“smart home”**, wait for the green LED, then say **“turn on the red
lamp”**. The red LED lights up and the controller confirms it aloud. The
ESP32-S3 recognizes English speech, switches lamps, and runs timers on the
board.

[Voice command manual](#voice-command-manual) ·
[Flash the controller](#flash-the-board) ·
[Microphone demo](#run-the-microphone-demo) ·
[Speaker demo](#run-the-speaker-demo)

## Voice command manual

### Wake the controller

1. When the board is ready, say **“smart home”**. The serial monitor shows
   `listening for "smart home"`.
2. Wait for the green LED to come on, then say one command from the examples
   below. Start speaking within 10 seconds. A command can last up to
   30 seconds.
3. Listen for the reply. When the green LED goes out, say **“smart home”**
   again to start a new command. If the controller asks a question, wait
   until it finishes speaking and answer directly while the green LED stays on.

### Switch a lamp

| Say                    | What happens                                            |
| ---------------------- | ------------------------------------------------------- |
| Turn on the red lamp   | The red LED lights up.                                  |
| Turn the red lamp off  | The red LED goes out.                                   |
| Turn on the blue lamp  | The blue LED lights up.                                 |
| Turn off the blue lamp | The blue LED goes out.                                  |
| Turn it off            | Switches off the last lamp you successfully controlled. |

The lamps are the wired red and blue LEDs, and the controller confirms each
change aloud. You can put “on” or “off” before or after either lamp name, as
in “turn on the red lamp” or “turn the red lamp on”. You can add “please” at
the beginning or end.

To try a follow-up, turn on the red lamp, wait for the confirmation, say
“smart home” again, then say “turn it off”. If the controller has no previous
lamp to refer to, it asks you to repeat the full command with a lamp name.

### Answer a follow-up question

When a command leaves something out, the controller asks for it.

| You say          | The controller asks                          | Answer with    | Then                          |
| ---------------- | -------------------------------------------- | -------------- | ----------------------------- |
| Set a timer      | “For how long?”                              | “five minutes” | “Five-minute timer started”   |
| Cancel the timer | “How long is the timer?”                     | “five minutes” | “Five-minute timer cancelled” |
| Turn on          | “Which lamp, the red lamp or the blue lamp?” | “red”          | “Red lamp turned on”          |

Answer after the question finishes. “Turn on the lamp” asks the same question
as “turn on”, and you can also answer it with “the blue one”.

If the controller can’t use your answer, it asks again. A new command replaces
the unfinished one, even when the controller refuses the new command. For
example, “stop” after “How long is the timer?” ends the question with an
unknown command reply. While the controller asks which lamp, say the new
command in its usual wording, such as “turn off the red lamp”. To drop the
unfinished command, say “cancel” or “never mind”.

If you name an unknown lamp, wait for the reply, then repeat the full
command with “red lamp” or “blue lamp”.

### Set or cancel a timer

| Say                               | What happens                         |
| --------------------------------- | ------------------------------------ |
| Set a timer for thirty seconds    | Starts a 30-second timer.            |
| Start a five-minute timer         | Starts a five-minute timer.          |
| Cancel the five-minute timer      | Cancels a running five-minute timer. |
| Stop the two-minute timer         | Cancels a running two-minute timer.  |
| Cancel the timer for five minutes | Cancels a running five-minute timer. |

You can also give the duration in a second step: say “set a timer” or “cancel
the timer”, and answer the question.

Use one whole number from 1 to 99 and one unit (seconds, minutes, or hours).
“A” or “an” counts as one, as in “set an hour timer” or “stop a minute timer”.
Say the duration right after “for” or right before “timer”. “A”, “an”, “the”,
or “my” can come before a duration that precedes “timer”, as in “set my
ten-second timer” or “cancel a one-hour timer”. The controller
answers “Unknown command” when another word stands next to it, as in “set a
timer for about five minutes”, “set a timer to five minutes”, “set a timer five
minutes”, or “set a new five-minute timer”. Such a word can also deny the
duration, as in “set a timer for not five minutes”.
The controller corrects small recognition mistakes, so “set a timer for fife
minuets” still starts a five-minute timer. It reads “star” as a misheard
“start”, under the same rules: “star a five-minute timer” starts the timer, and
“star a not five-minute timer” does not. It can run up to four timers at once
and confirms each start or cancellation aloud, saying which timer it started or
cancelled. To cancel a timer, give its original duration. If several timers
started with that duration, the oldest one is cancelled first.

When a timer finishes, the controller announces it aloud, for example
“Your five-minute timer has elapsed”. If you're in a conversation, the
announcement waits until the conversation ends.

### If a command doesn't work

- **Green LED stays off.** Wait for the board to finish speaking, then try
  “smart home” again a little more slowly.
- **The controller says “Unknown command”.** Wake it again and try a short
  phrase from the tables. In the serial monitor, check the `transcript:`
  line to see what the board heard.

## Flash the board

Use an **Espressif ESP32-S3-DevKitC-1-N16R8** with 16 MiB flash and
8 MiB PSRAM. The ESP32-S3-DevKitC-1-N32R16V also works. You’ll need an INMP441
microphone, a MAX98357A amplifier and speaker, and the red and green LEDs. See
the [parts list](docs/hardware.md) and [wiring diagram](docs/wiring.md).

After installing the tools, connect the wired board over USB and run the
following from the repository root. [Tool setup](#install-the-tools)

```sh
. "$HOME/export-esp.sh"
just run n16r8 # for the N16R8
# just run n32r16v # for the N32R16V
```

`just run` downloads the models, writes the two speech models to flash, flashes
the firmware, and opens the serial monitor. The command model is compiled into
the firmware, so flashing the firmware installs it. When the monitor says
`listening for "smart home"`, try the [voice commands](#voice-command-manual).

Reopen the serial monitor without flashing with `just monitor`. To change the
default `info` log level, set `ESP_LOG` in `.cargo/esp-config.toml`.

## Install the tools

Have Rust and Cargo installed, along with a C compiler, `just`, `curl`, and
`shasum`. Clone the repository with its PicoTTS submodule.

```sh
git clone --recurse-submodules https://github.com/veeso/esp-smarthome-poc.git
cd esp-smarthome-poc
```

For an existing clone, fetch the submodule with `git submodule update --init`.

Install the ESP toolchain and the USB flashing tool.

```sh
cargo install espup espflash --locked
espup install --toolchain-version 1.100.0.0
```

Load the ESP environment in each shell before building or flashing firmware.

```sh
. "$HOME/export-esp.sh"
```

For host builds, tests, and formatting, also install the standard and nightly
toolchains.

```sh
rustup toolchain install 1.100 --component clippy,llvm-tools-preview
rustup toolchain install nightly --profile minimal --component rustfmt
```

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
. "$HOME/export-esp.sh"
just run_mic_demo n16r8 # for the N16R8
# just run_mic_demo n32r16v # for the N32R16V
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
. "$HOME/export-esp.sh"
git submodule update --init
just run_speaker_demo n16r8 # for the N16R8
# just run_speaker_demo n32r16v # for the N32R16V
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

## How the controller works

The controller uses Oído to transcribe speech and PicoTTS to speak the
reply. Lamp and timer commands both go through esp-agent with the
usem-500k-en model with INT8 weights, and a timer command then goes on to the
timer service.

The controller keeps the Oído acoustic and language models in the
`oido_am` and `oido_lm` flash partitions and reads them in place. The command
model is part of the firmware image and is read in place from flash too. Use
`just flash_oido_models` to refresh the speech models. See the
[controller partition table](crates/esp-smarthome-poc/partitions.csv) and
[on-device speech budget](docs/speech.md).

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
  text-to-speech engine. It builds for the ESP32-S3 and for regular computers,
  where its tests run.
- `crates/speaker-tts-demo` is the ESP32-S3 firmware of the speaker demo.

Speech recognition uses the [`oido-rs`](https://crates.io/crates/oido-rs) crate,
a `no_std` Rust port of the Oído speech-to-text engine. Speech synthesis uses
PicoTTS, a C engine, through `crates/picotts`. Its sources and voices come from
the [esp-picotts](https://github.com/DiUS/esp-picotts) git submodule in
`third_party/esp-picotts`.

## Use speaker playback in firmware

Before calling `Speaker::play` on the ESP32-S3, link and initialize an Embassy
time driver so the DMA waits can time out. For example, enable the `embassy`
feature of `esp-rtos` and call `esp_rtos::start` as shown in the
[microphone demo startup](crates/mic-stt-demo/src/firmware.rs).
With the default `esp-rtos` timer queue, call `Speaker::play` from an Embassy
task. If you use a different executor, use a time driver and timer queue
compatible with it; the default queue panics when a playback timeout tries to
register a non-Embassy waker.

## Run common tasks

See [Contributing](CONTRIBUTING.md) to work on a module.

Development recipes also use these tools:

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

Every build of the whole workspace compiles PicoTTS, so fetch its submodule
first with `git submodule update --init`.

The chip recipes download the Oído models, because the microphone demo embeds
them. Chip and host builds both embed the usem-500k-en embedding model, which
`just download_agent_model` fetches and the recipes run automatically.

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
firmwares as you flash or distribute them are too. The Oído speech models
are licensed separately under CC BY-NC-SA 4.0 with Lokutor's terms of use,
which exclude commercial use without a written license. See
[Run the microphone demo](#run-the-microphone-demo).

The controller firmware and the speaker demo firmware contain the PicoTTS engine
and voice from the `third_party/esp-picotts` submodule, which are licensed under
the Apache License 2.0. See [Run the speaker demo](#run-the-speaker-demo).
