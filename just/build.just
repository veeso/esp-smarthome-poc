# Standard Rust toolchain for regular computers; keep it equal to `workspace.package.rust-version`.
host_toolchain := "1.100"

# Cargo toolchain override for regular computers, which bypasses the ESP toolchain in rust-toolchain.toml.
host_cargo := "cargo +" + host_toolchain

# Firmware package, which builds only for the ESP32-S3.
firmware := "esp-smarthome-poc"

# Partition table of the controller firmware, with the factory app, the Oído model partitions and the model partition.
controller_partitions := "crates/esp-smarthome-poc/partitions.csv"

# Packages that build and test on regular computers.
host_packages := "--package esp-smarthome --package esp-smarthome-hw --package esp-smarthome-speech --package mic-stt-demo --package picotts --package speaker-tts-demo"

# Microphone speech-to-text demo firmware.
mic_demo := "mic-stt-demo"

# Speaker text-to-speech demo firmware.
speaker_demo := "speaker-tts-demo"

# Library packages, whose documentation and doctests run on regular computers.
host_libraries := "--package esp-smarthome --package esp-smarthome-hw --package picotts"

# Folder of the downloaded Oído models and test clips.
oido_assets_dir := "models/oido"

# Pinned Hugging Face revision of the Oído v2B models.
oido_model_url := "https://huggingface.co/lokutor-ai/oido-v2-realtime-int4/resolve/7cd4c5a5e942e691a572000b1952386c9fad5c80"

# Pinned upstream commit of the Oído test clips.
oido_clip_url := "https://raw.githubusercontent.com/lokutor-ai/oido/c8d60325ba8bffd4bad65a9ac63c713ee64d1aae/docs/demo/examples"

# Folder of the downloaded potion-base-2M embedding model.
agent_model_dir := "models/potion-base-2M"

# Pinned Hugging Face revision of potion-base-2M, the one esp-agent's example uses.
agent_model_url := "https://huggingface.co/minishlab/potion-base-2M/resolve/389b9f64be5aa4ae7a6bc6fe95ef20ce485ae5da"

# Packed potion-base-2M image that flash_agent_model writes to the model partition.
agent_model_image := "target/potion-base-2M.bin"

# Offset of the model partition in the controller partition table.
agent_model_offset := "0x1000000"

# Offset of the oido_am partition in the controller partition table.
oido_acoustic_offset := "0x400000"

# Offset of the oido_lm partition in the controller partition table.
oido_language_offset := "0xA00000"

# Download the potion-base-2M embedding model that the host tests embed and the controller's model partition holds.
[group('build')]
download_agent_model:
  #!/usr/bin/env bash
  set -euo pipefail
  mkdir -p "{{ agent_model_dir }}"
  for entry in \
    "model.safetensors f95ffde02ad06f63ae38eb9d400038cd5ccaf8411ec3cb650c6025113f96cbb8" \
    "tokenizer.json e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50"
  do
    read -r name checksum <<< "$entry"
    path="{{ agent_model_dir }}/$name"
    if [ -f "$path" ] && echo "$checksum  $path" | shasum -a 256 -c --status; then
      continue
    fi
    echo "downloading $name"
    curl --fail --location --silent --show-error --output "$path.part" "{{ agent_model_url }}/$name"
    if ! echo "$checksum  $path.part" | shasum -a 256 -c --status; then
      rm -f "$path.part"
      echo "checksum mismatch for $name from {{ agent_model_url }}" >&2
      exit 1
    fi
    mv "$path.part" "$path"
  done

# Pack the potion-base-2M model into one image for the model partition of the controller.
[group('build')]
pack_agent_model: download_agent_model
  #!/usr/bin/env bash
  set -euo pipefail
  if ! command -v esp-agent-pack > /dev/null; then
    echo "esp-agent-pack is missing; install it with: cargo install --locked esp-agent-pack --version 0.6.0" >&2
    exit 1
  fi
  mkdir -p "$(dirname "{{ agent_model_image }}")"
  esp-agent-pack "{{ agent_model_dir }}" "{{ agent_model_image }}"

# Write the packed potion-base-2M model to the model partition of the N32R16V.
[group('build')]
flash_agent_model args="": pack_agent_model
  espflash write-bin --chip esp32s3 {{ args }} {{ agent_model_offset }} "{{ agent_model_image }}"

# Download both Oído speech models.
_download_oido_models: \
  (_download_oido_asset oido_model_url "." "oido_v2b.tnm" "9e8b40913f532fb44b716a1f882f38b3b21e220713e417899aba32ace8c35066") \
  (_download_oido_asset oido_model_url "." "oido_v2.tlm" "8329a4c94992653f6d1592be1d7747f2d3009473767d0d25c81c17a72af91283")

# Download the Oído models and test clips that the demo and its bench example use.
[group('build')]
download_oido_assets: _download_oido_models _download_oido_clips

_download_oido_clips: \
  (_download_oido_asset oido_clip_url "clips" "b05.wav" "66c6582b36f92d2e62e2103dccb999a55c01eb237c6e5aa60fa0ed3548233854") \
  (_download_oido_asset oido_clip_url "clips" "b14.wav" "d32a966cb9aeb13f4c33da901a05b4fb07cc76434e42246c3800f98766804851") \
  (_download_oido_asset oido_clip_url "clips" "b16.wav" "2b138df7e2bdf5c54c99c7a6b9878efffdd112eb3591ac4cb21c42950eb91ed8")

_download_oido_asset url folder name checksum:
  #!/usr/bin/env bash
  set -euo pipefail
  mkdir -p "{{ oido_assets_dir }}/{{ folder }}"
  path="{{ oido_assets_dir }}/{{ folder }}/{{ name }}"
  if [ -f "$path" ] && echo "{{ checksum }}  $path" | shasum -a 256 -c --status; then
    exit 0
  fi
  echo "downloading {{ name }}"
  curl --fail --location --silent --show-error --output "$path.part" "{{ url }}/{{ name }}"
  if ! echo "{{ checksum }}  $path.part" | shasum -a 256 -c --status; then
    rm -f "$path.part"
    echo "checksum mismatch for {{ name }} from {{ url }}" >&2
    exit 1
  fi
  mv "$path.part" "$path"

# Write the Oído models to the oido_am and oido_lm partitions of the N32R16V.
[group('build')]
flash_oido_models args="": _download_oido_models
  espflash write-bin --chip esp32s3 {{ args }} {{ oido_acoustic_offset }} "{{ oido_assets_dir }}/oido_v2b.tnm"
  espflash write-bin --chip esp32s3 {{ args }} {{ oido_language_offset }} "{{ oido_assets_dir }}/oido_v2.tlm"

# Build the firmwares and the libraries for the ESP32-S3.
[group('build')]
build_s3 args="": download_oido_assets pack_agent_model
  cargo build --locked --workspace {{ args }}

# Build every target for this computer.
[group('build')]
build_host args="": download_agent_model
  {{ host_cargo }} build --locked {{ host_packages }} --all-targets --target host-tuple {{ args }}

# Build for the ESP32-S3 and for this computer in debug mode.
[group('build')]
build args="": (build_s3 args) (build_host args)

# Build for the ESP32-S3 and for this computer in release mode.
[group('build')]
release args="": (build_s3 ("--release " + args)) (build_host ("--release " + args))

# Write the speech and command models, flash the controller firmware in release mode to the N32R16V, and open the serial monitor.
[group('build')]
[arg('args', pattern='(|-.*)')]
run args="": flash_oido_models flash_agent_model
  cargo run --locked --release --package {{ firmware }} --config 'target.xtensa-esp32s3-none-elf.runner="espflash flash --monitor --chip esp32s3 --flash-size 32mb --partition-table {{ controller_partitions }}"' {{ args }}

# Flash the microphone demo in release mode and open the serial monitor; board is n16r8 or n32r16v.
# The N16R8 has quad flash, which reads the models at QIO 80 MHz instead of the default DIO 40 MHz.
[group('build')]
run_mic_demo board args="": _download_oido_models
  {{ if args =~ '(^|\s)--example[=\s]' { "just _download_oido_clips" } else { "" } }}
  cargo run --locked --release --package {{ mic_demo }} --config 'target.xtensa-esp32s3-none-elf.runner="espflash flash --monitor --chip esp32s3 {{ if board == "n16r8" { "--flash-size 16mb --flash-mode qio --flash-freq 80mhz" } else if board == "n32r16v" { "--flash-size 32mb" } else { error("board must be n16r8 or n32r16v") } }}"' {{ args }}

# Flash the speaker demo in release mode and open the serial monitor; board is n16r8 or n32r16v.
[group('build')]
run_speaker_demo board args="":
  cargo run --locked --release --package {{ speaker_demo }} --config 'target.xtensa-esp32s3-none-elf.runner="espflash flash --monitor --chip esp32s3 {{ if board == "n16r8" { "--flash-size 16mb --flash-mode qio --flash-freq 80mhz" } else if board == "n32r16v" { "--flash-size 32mb" } else { error("board must be n16r8 or n32r16v") } }}"' {{ args }}

# Open the serial monitor without flashing.
[group('build')]
monitor args="":
  espflash monitor {{ args }}

# Remove Cargo build artifacts.
[group('build')]
[confirm("Are you sure you want to clean the build artifacts?")]
clean:
  cargo clean
