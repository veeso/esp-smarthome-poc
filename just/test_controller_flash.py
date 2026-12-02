"""Check speech asset dependencies and the controller's model and firmware writes."""

import csv
import shlex
import subprocess
from pathlib import Path


def asset_commands(*recipe):
    run = subprocess.run(["just", "--dry-run", *recipe], check=True, capture_output=True, text=True)
    lines = run.stderr.splitlines()
    for line in run.stderr.splitlines():
        if line.startswith("just "):
            lines.extend(asset_commands(*shlex.split(line)[1:]))
    return lines


def main():
    for recipe in (["run_mic_demo", "n16r8"], ["run_mic_demo", "n32r16v"], ["test"], ["coverage"]):
        assert not any(".wav" in line for line in asset_commands(*recipe)), f"{recipe} requires benchmark clips"

    benchmark = asset_commands("run_mic_demo", "n16r8", "--example oido-bench")
    for clip in ("b05.wav", "b14.wav", "b16.wav"):
        assert any(clip in line for line in benchmark), f"benchmark provisioning omitted {clip}"

    table = Path("crates/esp-smarthome-poc/partitions.csv")
    offsets = {}
    with table.open() as partitions:
        for row in csv.reader(line for line in partitions if line.strip() and not line.startswith("#")):
            offsets[row[0].strip()] = int(row[3].strip(), 0)

    expected = {
        "models/oido/oido_v2b.tnm": offsets["oido_am"],
        "models/oido/oido_v2.tlm": offsets["oido_lm"],
        "target/potion-base-2M.bin": offsets["model"],
    }
    run = subprocess.run(
        ["just", "--dry-run", "run"], check=True, stderr=subprocess.PIPE, text=True
    )
    assert ".wav" not in run.stderr, "controller provisioning requires benchmark clips"
    writes = {}
    flashed = False
    for line in run.stderr.splitlines():
        if line.startswith("espflash write-bin "):
            assert not flashed, "model write follows the firmware flash"
            offset, filename = shlex.split(line)[-2:]
            assert filename not in writes, f"duplicate write of {filename}"
            writes[filename] = int(offset, 0)
        elif line.startswith("cargo run "):
            args = shlex.split(line)
            assert args[args.index("--package") + 1] == "esp-smarthome-poc"
            runner = args[args.index("--config") + 1].split("=", 1)[1].strip('"').split()
            assert runner[:2] == ["espflash", "flash"]
            assert runner[runner.index("--partition-table") + 1] == str(table)
            assert writes == expected, f"model writes before firmware flash: {writes!r}"
            flashed = True

    assert flashed, "just run omitted the controller firmware flash"


if __name__ == "__main__":
    main()
