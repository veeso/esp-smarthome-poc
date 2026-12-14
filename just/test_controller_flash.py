"""Check speech asset dependencies, the partition table and the controller flash recipe."""

import csv
import shlex
import subprocess
from pathlib import Path

FLASH_SIZE = 16 * 1024 * 1024
BOARD_FLASH_ARGS = {
    "n16r8": ["--flash-size", "16mb", "--flash-mode", "qio", "--flash-freq", "80mhz"],
    "n32r16v": ["--flash-size", "32mb"],
}


def asset_commands(*recipe):
    run = subprocess.run(["just", "--dry-run", *recipe], check=True, capture_output=True, text=True)
    lines = run.stderr.splitlines()
    for line in run.stderr.splitlines():
        if line.startswith("just "):
            lines.extend(asset_commands(*shlex.split(line)[1:]))
    return lines


def check_controller(board, table, expected):
    run = subprocess.run(
        ["just", "--dry-run", "run", board], check=True, stderr=subprocess.PIPE, text=True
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
            assert runner == [
                "espflash", "flash", "--monitor", "--chip", "esp32s3",
                *BOARD_FLASH_ARGS[board], "--partition-table", str(table),
            ], f"{board} runner: {runner!r}"
            assert writes == expected, f"model writes before firmware flash: {writes!r}"
            flashed = True
    assert flashed, f"just run {board} omitted the controller firmware flash"


def main():
    for recipe in (["run_mic_demo", "n16r8"], ["run_mic_demo", "n32r16v"], ["test"], ["coverage"]):
        assert not any(".wav" in line for line in asset_commands(*recipe)), f"{recipe} requires benchmark clips"

    benchmark = asset_commands("run_mic_demo", "n16r8", "--example oido-bench")
    for clip in ("b05.wav", "b14.wav", "b16.wav"):
        assert any(clip in line for line in benchmark), f"benchmark provisioning omitted {clip}"

    for recipe in (["run", "n16r8"], ["build_s3"], ["clippy_s3"], ["doc_s3"], ["build_host"], ["test"]):
        assert any("veeso/usem-500k-en/resolve" in line for line in asset_commands(*recipe)), (
            f"{recipe} does not download the command model"
        )

    table = Path("crates/esp-smarthome-poc/partitions.csv")
    offsets = {}
    with table.open() as partitions:
        for row in csv.reader(line for line in partitions if line.strip() and not line.startswith("#")):
            name, offset, size = row[0].strip(), int(row[3].strip(), 0), int(row[4].strip(), 0)
            assert offset + size <= FLASH_SIZE, f"{name} ends past 16 MiB"
            offsets[name] = offset

    expected = {
        "models/oido/oido_v2b.tnm": offsets["oido_am"],
        "models/oido/oido_v2.tlm": offsets["oido_lm"],
    }
    for board in BOARD_FLASH_ARGS:
        check_controller(board, table, expected)
    unknown = subprocess.run(["just", "--dry-run", "run", "n8r2"], capture_output=True, text=True)
    assert unknown.returncode != 0, "just run accepts an unknown board"


if __name__ == "__main__":
    main()
