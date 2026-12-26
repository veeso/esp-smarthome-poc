# AGENTS.md

Guidance for coding agents working in this repository.

## Project context

This repository is a smart home proof of concept for the ESP32-S3, written in
bare-metal Rust. It is a virtual Cargo workspace: the hardware-independent
`no_std` library lives in `crates/esp-smarthome`, and the firmware lives in
`crates/esp-smarthome-poc`. The “smart home” microphone demo firmware lives in
`crates/mic-stt-demo`, and depends on the published `oido-rs` crate, a `no_std`
Oído speech-to-text port. The speaker text-to-speech demo firmware lives in
`crates/speaker-tts-demo`, and speaks through `crates/picotts`, the `no_std`
bindings to the PicoTTS C engine. PicoTTS sources and voices come from the
`third_party/esp-picotts` git submodule. The setup follows `veeso/esp-agent`.

The toolchain is the espup `esp` toolchain 1.100.0.0 with edition 2024. The
libraries and the hardware-independent modules of the demos also build and test
on regular computers with the standard Rust toolchain 1.100. Keep these
synchronized:

- `rust-toolchain.toml`
- `workspace.package.rust-version` in `Cargo.toml`
- `host_toolchain` in `just/build.just`
- the `version:` input of `esp-rs/xtensa-toolchain` and every
  `RUSTUP_TOOLCHAIN` in `.github/workflows/`

## Working rules

- Every voice command must go through esp-agent. Speech recognition mishears
  words, so never match a transcript with a handwritten parser before, after, or
  instead of the esp-agent turn. Add new commands to the `VoiceCommand`
  vocabulary.
- Read the relevant source, documentation, configuration, and tests before
  making changes.
- Keep changes scoped to the requested task and preserve unrelated user work.
- Use existing project patterns before adding new abstractions.
- Add or update focused tests before changing behavior.
- Tests are the verification. Never plan, request, or list a run on a board,
  such as flashing the firmware or speaking to it, after an implementation. Do
  not make a pull request a draft for it. Only a change to the wiring, pins, or
  board hardware needs a board, and then the user decides.
- Update user documentation when commands, public APIs, configuration, or
  workflows change.
- Use `git`; never use `jj` or git worktrees.
- Never open a GitHub issue without prior user approval.
- Do not stage or commit local plans. Planning state belongs under the ignored
  `docs/superpowers/`, `.superpowers/`, or `.claude/plans/` directories.

## Source layout

- `crates/esp-smarthome/src/lib.rs` contains the library API and its focused
  unit tests. The library depends on no HAL, enables no chip features, and must
  build for both the ESP32-S3 and Linux x86_64.
- `crates/esp-smarthome/src/voice_input.rs` holds the conversation state of
  `VoiceInput`. Its submodules hold the wake phrase, the high-pass filter, and
  the wake detector and command capture state machines.
- `crates/esp-smarthome/src/flash_map.rs` plans the MMU pages where the
  controller maps flash partitions into the data bus.
- `crates/esp-smarthome/src/lamps.rs` holds the catalog of the red and blue
  lamps and the switch that drives them.
- `crates/esp-smarthome/src/command_processor.rs` runs each transcript
  through an esp-agent draft conversation, for lamps and timers, asks for a
  missing lamp or duration, and words the reply. Its submodules hold the
  command vocabulary, the targets, the turn handler, and the reply templates.
- `crates/esp-smarthome/src/timers.rs` defines timer controls. Its submodules
  parse spoken durations and run the timer service, and no longer parse
  commands.
- `crates/esp-smarthome-poc/src/main.rs` is the firmware entry point.
  `voice_input.rs` connects the indicator and listener under `voice_input/`
  to the library's capture and playback sequencing. `partition.rs` reads the
  partition table once and finds the two Oído partitions by label.
  `agent_model.rs` embeds the command model, and
  `speech_models.rs` maps the Oído models from the `oido_am`
  and `oido_lm` partitions with the one `unsafe` function in
  `speech_models/flash_map.rs`. `command_processor/led_lamp.rs` drives the red
  and blue LEDs as the lamps. `timer_service.rs` runs the timer service task, which
  announces elapsed timers through `VoiceInput`.
- `crates/esp-smarthome-speech` holds the ESP32-S3 speech runtime shared by
  the controller and microphone demo. Its modules configure the heaps, start
  the second core, load Oído from model slices that the caller provides, and
  capture filtered microphone audio with the shared segmenter settings. It
  embeds no model.
- `crates/mic-stt-demo/src/main.rs` is the microphone demo entry point.
  `state.rs` uses the library's wake matcher. `oido_models.rs` embeds the Oído
  models, and its build script checks that they exist. After its raw microphone
  self-test, `firmware.rs` uses the shared speech runtime for capture.
- `crates/picotts/src/lib.rs` contains the safe PicoTTS API, and `ffi.rs` the C
  declarations. Its `build.rs` compiles the C core of the submodule, with the
  replacement file and platform layers in `csrc/`. The crate is licensed under
  Apache-2.0.
- `crates/speaker-tts-demo/src/main.rs` is the speaker demo entry point.
  Hardware-independent logic lives in `phrases.rs`, and the chip code in
  `firmware.rs` and under `firmware/`. It plays through the speaker driver of
  `esp-smarthome-hw`.
- `third_party/esp-picotts` is a pinned git submodule. Never edit the files in
  it. Run `git submodule update --init` before building.
- The Oído models and test clips are downloaded into the ignored `models/oido/`
  directory. The controller flashes the models to the `oido_am` and `oido_lm`
  partitions, and the microphone demo and its bench example embed them. The
  bench example also needs the clips.
- The usem-500k-en embedding model is downloaded into the ignored
  `models/usem-500k-en/` directory. The host build, test, coverage and Clippy
  recipes download it first, and so do the chip build, Clippy and rustdoc
  recipes. The host tests and the controller embed it with `model!`.
- `.cargo/config.toml` sets the default target, runner, and build flags.
  `.cargo/esp-config.toml` holds user and runtime settings such as `ESP_LOG`.
- Put logic that does not touch hardware in the library, so it can be tested.
- Use `module_name.rs`; never introduce `mod.rs`.

## ESP notes

- Load `$HOME/export-esp.sh` before building the firmware.
- Avoid `std`; use `core` and embedded-friendly crates.
- `alloc` is enabled. If allocations fail, adjust the heap sizes in the
  shared speech runtime's `heap.rs`.
- `just run <board>` flashes the controller with the controller partition
  table and opens the monitor; `<board>` is `n16r8` (the main board) or
  `n32r16v`.
- The command model is compiled into the firmware. `just run` writes the Oído
  models to the `oido_am` and `oido_lm` partitions before the firmware.
  `just flash_oido_models` rewrites only the speech models.
- `just run_mic_demo <board>` flashes the microphone demo and opens the
  monitor; `<board>` is `n16r8` or `n32r16v`.
- `just run_speaker_demo <board>` flashes the speaker demo and opens the
  monitor; `<board>` is `n16r8` or `n32r16v`.
- Run `git submodule update --init` once before building, because `picotts`
  compiles the submodule.
- Chip recipes download the Oído assets and usem-500k-en themselves.

## Rust conventions

- Follow `rustfmt.toml` and format Rust through `just fmt`.
- Clippy must pass with warnings denied.
- Public library modules and items require canonical rustdoc documentation.
- Avoid `unsafe` unless the task requires it and its safety invariants are
  documented and tested.
- Use named format placeholders instead of positional `{}` arguments.
- Prefer `#[expect]` with a reason over `#[allow]` for local lint overrides.
- Keep dependency entries and feature definitions alphabetically sorted.
- Use bare, minimal dependency versions in `Cargo.toml`.

## Command interface

Use [`just`](https://just.systems) recipes when one exists. Do not bypass a
recipe with an ad hoc `cargo` or tool command. If a recurring task has no
recipe, add a focused recipe before using it.

Run `just` to list every command. The primary recipes are:

```sh
just download_oido_assets
just download_agent_model
just build
just build_s3
just build_host
just release
just run n16r8
just flash_oido_models
just run_mic_demo n16r8
just run_speaker_demo n16r8
just monitor
just test
just coverage
just fmt
just fmt_check
just lint "-- -D warnings"
just doc
just deny
just scan_secrets
just check
just setup_githooks
```

Recipes with the suffix `_s3` run for the chip, and recipes with the suffix
`_host` run for the computer. The unsuffixed recipe runs both.

`just check` is the required local quality gate. It runs formatting checks,
Clippy and rustdoc with warnings denied for both targets, cargo-deny, and the
test suite.

When invoking compilation or test commands from the CLI, never request
parallelism greater than eight. This is an invocation constraint; do not encode
the local cap in tracked project files.

## Required tools

The local recipes expect:

- espup with the `esp` toolchain 1.100.0.0, and rustup.
- The standard Rust toolchain 1.100 with `clippy` and `llvm-tools-preview`.
- espflash.
- just.
- curl and shasum for `just download_oido_assets` and
  `just download_agent_model`.
- A C compiler for the computer, which builds PicoTTS for the computer targets.
- cargo-nextest for running tests and Python 3 for checking the flash recipe.
- dprint 0.56.1 and nightly rustfmt.
- cargo-deny.
- TruffleHog.
- git-cliff.
- cargo-llvm-cov for coverage.
- zizmor for workflow changes.
- shellcheck for shell hook changes.

If a required tool is unavailable, report it explicitly. Do not claim its check
passed or silently replace the repository command with a weaker check.

## Documentation

- Write task-oriented documentation with runnable examples.
- Use ATX headings and fenced code blocks with language identifiers.
- Keep Markdown lines readable, tables aligned, and files terminated by one
  newline.
- Run `fmt-md-tables -i <file>` after editing a Markdown file that contains a
  table.

## GitHub Actions

- Run `zizmor .github/workflows` after every workflow change until it exits
  successfully with no findings.
- Pin every external action to the full commit SHA of its latest stable release
  and record the exact matching tag in a trailing comment.
- Declare explicit least-privilege permissions.
- Set `persist-credentials: false` on checkout steps unless later authenticated
  Git operations are explicitly required.
- Set `submodules: true` on the checkout step of jobs that compile the code.
- Never interpolate attacker-controlled GitHub expressions directly into a
  shell script. Pass values through `env` and quote the shell variable.

## Git and releases

- Use Conventional Commits with an imperative, lower-case description.
- Do not add agent attribution, session links, or agent `Co-Authored-By` lines.
- Inspect the diff before staging or committing changes.
- Generate release notes with `just changelog_preview <version>` and
  `just changelog <version>`.
- Verify packages locally with `just publish "--dry-run --allow-dirty"`.
- Live publication uses crates.io trusted publishing through
  `.github/workflows/publish.yml`.
