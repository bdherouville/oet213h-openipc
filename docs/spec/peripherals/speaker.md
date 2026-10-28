# Speaker (`speaker`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | SoC internal codec (acodec) DAC → amplifier → speaker; amplifier part unknown | measured (AO dev 0 innercodec plays); vendor-firmware |
| Bus | MPP AO device 0, I²S master, `AIO_I2STYPE_INNERCODEC` | measured (tools/oet-probe/csrc/mpp_shim.c) |
| GPIOs | **GPIO50** = gpiochip48 (`120d6000.gpio_chip`) line 2, amplifier enable, **active high**: `direction low`, wait ≥25.1 ms, `value 1` | vendor-firmware (oet-hwd/speaker_gpio.h; stock kgpio `speak_switch`, flag out-low); measured |
| Pinmux | reg `0x112f0010` reads `0x500` (GPIO function) | vendor-firmware (oet-hwd/speaker_gpio.h); measured (`devmem 0x112f0010` = 0x500 in the 2026-10-24 inventory snapshot) |

## Linux interface

| Item | Value |
| --- | --- |
| Modules | `open_aio`, `open_acodec`, `open_ao` (plus the open_osal/base/sys stack) |
| Device node / API | `/dev/acodec` (ioctls), MPP `HI_MPI_AO_*` through `/opt/oet-camera/libmpi.so`; `/sys/class/gpio/gpio50` |
| Loaded by | `/usr/sbin/oet-video-start` from `contrib/oet213h/oet-start.sh:27` |
| Sequence | VB pool 4096×12 → SYS_Init → acodec reset, I2S1 FS 48 kHz, DAC L/R power on and unmute → AO attr 48 kHz mono 16-bit, 960 samples/frame → AO_Enable, EnableChn, SetVolume → amplifier on → SendFrame… → amplifier off |

## Smoke test

```sh
tools/oet run "/run/oet-probe tone 0"     # 1 kHz, 2 s, AO volume 0 dB; a human listens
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

Smoke-test output:

```text
OET_PROBE_AMP gpio50=1
OET_PROBE_AMP gpio50=0
OET_PROBE_TONE hz=1000 seconds=2 volume_db=0 samples=96000
```

Heard by the user: "Barres + bip OK" (and earlier "j'ai entendu le haut parleur").

## oetd

- Kind: output command
- `get`: `{ "amp": bool, "volume_db": int, "level": 0-32767 }` (level = output RMS, which feeds the volume meter)
- `set`: `tone <hz> <ms>`, `volume <db>` (oetd/src/backend/speaker.rs:48). PCM playback is `stream pcm play` on the socket ([oetd-services.md](../oetd-services.md)), not a `set`.
- Screen tile: speaker icon with a live output volume meter

## Known limits

- Maximum volume, frequency response and amplifier part are not measured.
- AO and AI share SYS/VB with the camera. The reference code had a shared-SYS mode with the camera as owner; who owns SYS/VB is still to be decided in oetd.
