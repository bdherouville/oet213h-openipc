# Microphone (`mic`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | SoC internal codec (acodec) ADC, mic on mixer input IN1; mic capsule part unknown | measured; vendor-firmware (oet-hwd/audio_capture.c:82) |
| Bus | MPP AI device 0, I²S master, `AIO_I2STYPE_INNERCODEC` | measured |
| GPIOs | none | vendor-firmware (no mic entry in the QPTSV2R2B09 table) |

## Linux interface

| Item | Value |
| --- | --- |
| Modules | `open_aio`, `open_acodec`, `open_ai` |
| Device node / API | `/dev/acodec` (`ACODEC_SET_MIXER_MIC` IN1, mic gain 7 L/R, input volume dB), MPP `HI_MPI_AI_*` |
| Loaded by | `/usr/sbin/oet-video-start` from `contrib/oet213h/oet-start.sh:27` |
| Start-up | the ADC start-up transient reaches the rail; drop the first 15 frames (300 ms) |

## Smoke test

```sh
tools/oet run "/run/oet-probe mic 20"     # 2 s at 48 kHz mono, input 20 dB; run once quiet, once while clapping
```

## Evidence

Fresh boot on 2026-10-24: `tools/oet boot oet213h-ram-media.uImage` (reboot -f, Ctrl-C at autoboot, tftpboot, bootm). The image came from
`make BOARD=oet213h_s543_platform` (`build/oet213h-1792877529-ram`, uImage sha256 `a89cd645…`). Unit `48:ea:63:xx:xx:aa`, boot_id `990ca592-ee73-4731-b8f1-584de5c90589`.
Boot console:

```text
OET_NET mac=48:ea:63:xx:xx:aa
OET_CAMERA_MODULES_READY
OET_VIDEO_MODULES_READY
OET_FB_READY fb1 addr=0x80800000 600x1024 pitch=1200 frames=2 format=argb1555
OET_MEDIA ok
```

Smoke-test output, quiet room, then the user clapping and talking near the unit:

```text
OET_PROBE_MIC seconds=2 input_db=20 rms=6.6 peak=30
OET_PROBE_MIC seconds=2 input_db=20 rms=29.0 peak=1237
```

## oetd

- Kind: input (stream and level)
- `get`: `{ "level_rms": float, "peak": int }` over the last 100 ms
- `set`: `gain <db>`
- Screen tile: microphone icon with a live input volume meter

## Known limits

- The clap peak is only 1237/32767 at 20 dB input gain; the gain range and the sensitivity are not calibrated.
- AI and AO share SYS/VB and the codec. Full-duplex use (doorbell-style) has not been tested here.
