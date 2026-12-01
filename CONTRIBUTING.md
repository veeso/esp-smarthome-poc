# Contributing

Start with the [toolchain setup](README.md#install-the-tools) and read the
[AI policy](AI_POLICY.md) before submitting a contribution.

## Work on a module

Keep device capabilities, catalog lookup and turn handling in the
`esp-smarthome` library so they can be exercised on a computer. Keep the
controller's microphone, amplifier and LED interfaces and their GPIO and
I²S drivers in `esp-smarthome-hw`. Firmware owns memory setup and passes
the board's pins and peripherals to the drivers.

Add a focused host test for a behavior change, document public Rust items
with rustdoc, and run the tests from the workspace root. They compile PicoTTS,
so fetch its submodule first.

```sh
git submodule update --init
just test
```

## Verify a change

Load the ESP environment, fetch the PicoTTS submodule, and download the speech
models before running the full quality gate. Every chip build of the controller
firmware and the microphone demo needs the models.

```sh
. "$HOME/export-esp.sh"
git submodule update --init
just download_oido_assets
just fmt
just check
```

The host recipes download the potion-base-2M embedding model that the command
processor tests embed, so it needs no extra command.

For a hardware change, include the board variant, wiring and steps used to
test it. Use the [wiring diagram](docs/wiring.md) as the reference pin map.
Use `just run <board>` with the board connected to flash the release firmware
and open the serial monitor; `<board>` is `n16r8` or `n32r16v`.

## Submit a pull request

Use a Conventional Commit title, describe the user-visible result, link the
relevant issue and include the checks you ran. Fill in the AI disclosure in
the pull request template.
