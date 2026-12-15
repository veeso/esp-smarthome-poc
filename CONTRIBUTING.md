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

Load the ESP environment and fetch the PicoTTS submodule before running the
full quality gate. The chip recipes download the speech models, which the
microphone demo embeds.

```sh
. "$HOME/export-esp.sh"
git submodule update --init
just fmt
just check
```

The recipes download the usem-500k-en embedding model that the command
processor tests and the controller firmware embed, so it needs no extra
command.

Run `just test_oido_artifacts` to verify that the release controller excludes
both Oído payloads and that the microphone demo and its ESP32-S3 benchmark
embed them.

A software change needs no board run. The tests are its verification, and CI
does not run the firmware on hardware either.

Only a change to the wiring, the pins or the board hardware needs a board.
Then include the board variant, wiring and steps used to test it. Use the
[wiring diagram](docs/wiring.md) as the reference pin map. Use
`just run n16r8` with the N16R8 connected to write the speech models, flash
the release firmware, which embeds the command model, and open the serial
monitor.

## Submit a pull request

Use a Conventional Commit title, describe the user-visible result, link the
relevant issue and include the checks you ran. Fill in the AI disclosure in
the pull request template.
