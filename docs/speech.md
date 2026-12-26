# Speech budget for the 16 MiB controller

The ESP32-S3-DevKitC-1-N16R8 has **16 MiB flash and 8 MiB PSRAM**. The
N32R16V runs the same firmware. For free-form English input, the release
firmware with usem-500k-en and US English PicoTTS (2.67 MiB) and the Oído v2B
models (6.89 MiB) total about **9.55 MiB**. That leaves **6.45 MiB** of the
16 MiB flash for partitions and growth. Wake detection reuses the Oído models,
so it adds no model of its own.

The current controller release, with the PicoTTS voice, the esp-agent
command processor and the embedded usem-500k-en model, occupies
**2,798,000 bytes** (67.77%) of the 4,128,768-byte factory partition of
`crates/esp-smarthome-poc/partitions.csv`. The model data is 666,252 bytes of
that. With both Oído models embedded, as before they moved to their own
partitions, the image took 9,185,504 bytes.
This is the application image without the bootloader or partition table.
Reproduce the measurement with espflash 4.7.0 and the repository release
profile (fat LTO, size optimization, Oído at optimization level 3):

```sh
. "$HOME/export-esp.sh"
just build_s3 '--release --package esp-smarthome-poc'
image_dir=$(mktemp -d)
espflash save-image --chip esp32s3 --flash-size 16mb \
  --partition-table crates/esp-smarthome-poc/partitions.csv \
  target/xtensa-esp32s3-none-elf/release/esp-smarthome-poc \
  "$image_dir/controller.bin"
wc -c "$image_dir/controller.bin"
```

The command model is in the image, so the firmware reads it in place from
flash and boot makes no copy of it into PSRAM. It needs no partition and no
separate flash step. The previous command model, 8,015,160 bytes packed, did
not fit the N16R8's PSRAM once copied.

The Oído models are not in the image. The 5,931,424-byte acoustic model
lives in the 6 MiB `oido_am` partition at `0x400000`, and the 1,288,852-byte
language model in the 2 MiB `oido_lm` partition at `0xA00000`. The last
partition ends at `0xC00000` (12 MiB), which leaves 4 MiB of the N16R8's flash
free, and the same table serves the N32R16V. `just run` writes both models
before the firmware, and `just flash_oido_models` rewrites only them. Copying
the speech models into PSRAM would use another 6.89 MiB. The controller
maps both speech partitions into the data bus after `heap::init`, so their
MMU pages follow the PSRAM mapping. It verifies both SHA-256 digests at boot,
and the parsers read the weights in place
through the data cache. The mapped addresses are aligned to 64 KiB, which
satisfies the 16-byte alignment of the models. The firmware image, the PSRAM
and the two partitions fit in the free MMU pages; if they ever do not,
the firmware panics with the needed and the free page counts. A partition that
is missing, erased or not a valid model stops the firmware with a message that
names `just run`.

The N16R8 has 8 MiB of PSRAM. This is the worst case, and the total is an
estimate until a board run confirms it:

| PSRAM use (worst case)                   |                Bytes |
| ---------------------------------------- | -------------------: |
| Oído, 30 s clip, peak (host, 64-bit)     |            2,537,759 |
| PicoTTS engine (`picotts::MEMORY_BYTES`) |            1,100,000 |
| Command buffer                           |              966,400 |
| Reply buffer                             |              320,000 |
| Total, of 8,388,608 on the N16R8         | 4,924,159 (4.70 MiB) |

The Oído row is a measurement on a computer. On an N16R8 with nothing wired,
the firmware boots, maps both speech models and logs 5,955,080 bytes of free
heap after setup, before the first command. Peak use during a command is not
measured yet.

The command buffer reserves 966,400 bytes in PSRAM for 30 seconds of mono
16 kHz PCM16 and 3,200 pre-roll samples. Peak internal RAM, peak PSRAM and
time from the end of a spoken command to its final transcript are pending a
representative board run. Record the command and its duration with the timing.
The decoder log measures inference after the segmenter has closed the clip.

For reply playback, the controller initially reserves 320,000 bytes of PSRAM
for ten seconds of 16 kHz PCM16. Longer replies use more memory as needed.
If the samples do not fit, the controller reports a synthesis failure and
keeps the amplifier off. It releases oversized buffers before listening again.

## What goes into flash

- **Controller image, 2.67 MiB.** The measured release image is 2,798,000
  bytes. It includes PicoTTS and its voice, and usem-500k-en with INT8 rows
  (666,252 bytes of model data). Count it once. [esp-agent model and firmware
  sizes][agent]
- **Free-form English STT, 6.89 MiB of models.** Oído v2B's acoustic and
  language models total 7,220,276 bytes. Pass the transcript to
  `DraftConversation::turn`, which can dispatch actions supported by the lamp
  catalog. Oído's timed board benchmarks used audio fed from flash. Its engine
  uses GPLv3 and its weights carry noncommercial terms. [Oído][oido] ·
  [Model files][oido-files]
- **English synthesis, about 1.53 MiB, already in the image.** US English
  PicoTTS voice files are 1,428,064 bytes combined. The port reports roughly 175 KB of code and
  streams 16 kHz, 16-bit audio. Embed one language. Espressif's own TTS
  supports Chinese and its published flash figure is 2.2 MB.
  [PicoTTS port][pico] · [US voice assets][voices] ·
  [Espressif TTS][tts] · [Espressif benchmark][bench]

## Wake phrase and listening indicator

While idle, the controller listens for “smart home” and the green indicator
is off. A match opens one command window: the indicator lights once the
microphone records, and stays on through transcription, command handling and
reply playback. The microphone stops when recording ends and stays stopped
until playback finishes or input resets. Ten seconds of silence, a capture
error or a transcript with no words ends the interaction and turns the
indicator off. A missed initial command sends nothing. A missed answer sends
one `Request::Cancel` so the processor clears the pending question.
Successful question playback keeps the indicator on and opens a fresh answer
window without a wake phrase. Failed question playback sends one
`Request::Cancel` and turns the indicator off. All other playback completions
turn the indicator off and return to wake detection. Only a successful lamp
command changes the red or blue LED. While idle, the controller stops listening to
speak an elapsed timer with the indicator off, then listens for “smart home”
again.

There is no separate wake-word model. The controller transcribes each short
burst of speech with Oído and checks the text for the phrase, as the
[microphone demo](../README.md#run-the-microphone-demo) does. The English model
cannot transcribe a word such as “doufu”, while “smart home” comes out right
or within a few letters. Close spellings such as “smart ham” therefore count,
and so does a transcript of at most four words that holds “smart” or “home”.
Measure missed wakes and false activations on the board.

## Smaller speech options

For a fixed-command demo, English MultiNet 5 Q8 recognizes registered
phrases such as “turn on the lamp”. Its three model files total 2,177,064 bytes
(2.08 MiB). Using it in place of Oído brings the subtotal to about 4.74 MiB.
This configuration requires a predefined vocabulary. [Model files][mn5] ·
[Recognition API][multinet]

A smaller playback milestone can use prerecorded English replies. Ten seconds
total at 16,000 samples/s × 2 bytes costs 320,000 bytes (0.31 MiB) plus
headers. Clips cover a fixed script. PicoTTS can say a newly supplied name or
sentence without recording another clip.

For comparison, the quantized Whisper tiny.en Q5_1 weights alone are 31 MiB.
For unrestricted dictation with that model, a companion computer can return
text while the S3 still owns the catalog, dispatch and LED. [Whisper models][whisper]

## What to measure on the board

1. Build a single release app with one agent model, one English recognizer
   and one voice. Use serial flashing for the PoC. Two full OTA app slots
   require a separate budget. Compare the flashable app and speech
   assets with their actual partition sizes, including bootloader space,
   alignment and any data partitions. A debug ELF's file size includes
   information that never reaches flash. [Partition layout][partitions]
2. Boot the N16R8 and read the `heap after setup` line of the log, which
   shows the free heap once every service is up. Check the flash size reported
   in the boot log if the partition table cannot be read. If the `oido_am` or
   `oido_lm` partition is missing or holds an invalid model, use
   `just run n16r8` to flash the models and firmware. The N16R8 has quad
   flash, which `just run n16r8` reads at QIO 80 MHz. Compare the
   transcription time and the real-time factor in the log with the
   9,185,504-byte image that embedded the Oído models. The Oído firmware and
   PicoTTS port use ESP-IDF services. Prototype the C bindings, allocation,
   task and flash-mapping support required by bare-metal Rust.
   [Flash addressing][flash] · [Oído firmware][oido] · [PicoTTS port][pico]
3. Enable the board's PSRAM and measure peak internal RAM and PSRAM
   separately during capture, recognition, dispatch and playback. Include
   Oído's working buffers and weight cache, microphone buffers, stacks and
   agent scratch. PicoTTS reports just over 1.1 MB of RAM while initialized.
   The controller gives its allocator 65,552 bytes of reclaimed bootloader
   RAM, another 139,264 bytes of internal RAM, and the detected octal PSRAM.
   The worker has a separate 32 KiB internal stack. Model loading temporarily
   reserves free internal heap blocks so long-lived buffers use PSRAM.
   [Oído memory use][oido] · [PicoTTS memory use][pico]
4. Say “smart home” before each lamp command, then try silence and an
   unsupported phrase. Record wake detection to green indicator, end of
   command to red lamp change, and lamp change to first reply sample. Repeat after
   playback and verify the device state and spoken result agree.

[agent]: https://github.com/veeso/esp-agent/blob/v0.10.0/docs/src/models.md
[mn5]: https://github.com/espressif/esp-sr/tree/bb552f1a559396a17681299cb3e199a0f1a4520a/model/multinet_model/mn5q8_en
[multinet]: https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/speech_command_recognition/README.html
[pico]: https://github.com/DiUS/esp-picotts/tree/4ff043750e937587194a5cfc7c8b1bfe494183ae
[voices]: https://github.com/DiUS/esp-picotts/tree/4ff043750e937587194a5cfc7c8b1bfe494183ae/pico/lang
[tts]: https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/speech_synthesis/readme.html
[bench]: https://docs.espressif.com/projects/esp-sr/en/latest/esp32s3/benchmark/README.html
[oido]: https://github.com/lokutor-ai/oido
[oido-files]: https://huggingface.co/lokutor-ai/oido-v2-realtime-int4/tree/main
[whisper]: https://huggingface.co/ggerganov/whisper.cpp
[partitions]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-guides/partition-tables.html
[flash]: https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/api-reference/peripherals/spi_flash/spi_flash_optional_feature.html
