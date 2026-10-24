# Camera (`camera`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | SmartSens SC2310, 1920×1080, 12-bit Bayer (RGGB, inferred), wide-angle lens | measured (chip ID 0x23/0x11); spec [cleanroom/sc2310-init.md](../cleanroom/sc2310-init.md) |
| Control bus | I²C0 `0x120b0000`, 7-bit address 0x30, 16-bit register addresses | measured |
| Data bus | MIPI CSI-2 RX dev 0, lane divide 2+2, lanes {0,2}, RAW12 | measured (`/proc/umap/mipi_rx`) |
| Clock | 27 MHz, set by `open_sys_config sensors=sns0=sc2310_linear_1080p25_raw12_27m` | `/usr/sbin/oet-camera-start` |
| Mode | linear 1080p, VTS 1351 (0x0547) for 25 fps; 23.3 fps measured from the frame timestamps | spec §3; measured |

## Linux interface

| Item | Value |
| --- | --- |
| Modules | `open_isp`, `open_vi`, `open_vpss`, `open_mipi_rx`, `oet_isp_i2c` (plus the osal/base/sys stack), loaded at boot by `oet-camera-start` |
| Nodes / API | `/dev/i2c-0`, `/dev/hi_mipi`, `/dev/isp_dev`, `/dev/vi`; MPP `HI_MPI_VI_*`, `HI_MPI_ISP_*` through `/opt/oet-camera` |
| Sensor init | `tools/oet-probe/csrc/sc2310_public_mode.h`, 163 writes. It was written by the clean-room implementer from [cleanroom/sc2310-init.md](../cleanroom/sc2310-init.md), which REA derived from the stock `libsns_sc2310.so` (sha256 `a0a76af3…`). No vendor code or binary is shipped |
| Pipeline | sensor ID → MIPI RX0 attr → VB/SYS → VI dev 0 (MIPI, 1Mux) → pipe 0 offline, ISP **not** bypassed → raw dump → ISP (fixed AE/AWB from oet-hwd) → VI chn 0 NV21 |

Without the ISP back end the offline pipe drops every frame (attempt 2: `IntCnt 35, LostFrame 33`, `GetPipeFrame` rc `0xa010800e`).

## Smoke test

```sh
tools/oet run "cd /run; TMPDIR=/run /run/oet-probe camera"    # frame saved to /run/oet-camera.nv21
# host: pull it with nc, then  ffmpeg -f rawvideo -pix_fmt nv21 -s 1920x1080 -i oet-camera.nv21 -frames:v 1 out.png
```

## Evidence

Fresh boot on 2026-10-24: `tools/oet boot oet213h-ram-media.uImage` (image `build/oet213h-1792877529-ram`, uImage sha256 `a89cd645…`,
from `make BOARD=oet213h_s543_platform`). Unit `48:ea:63:xx:xx:aa`, boot_id `69f85cdf-9121-4ece-8646-03cf35540783`.
Boot console: `OET_NET mac=48:ea:63:xx:xx:aa`, then `OET_MEDIA ok`.

Smoke-test output (filtered to the result lines):

```text
OET_SENSOR_ID bus=0 address=0x30 reg3107=0x23 reg3108=0x11
OET_SENSOR_SC2310_IDENTIFIED
OET_SENSOR_MODE_READBACK_OK RAW12_1920x1080
OET_COLOR_SAVED nv21=1920x1080 bytes=3110400
OET_COLOR_CADENCE frames=100 pts_delta_us=4243139 fps=23.332 wall_s=4.334 process_cpu_s=0.274 cpu_percent=6.3
OET_SENSOR_STREAM_STOPPED
OET_ISP_CLEANUP_OK
OET_VI_CLEANUP_OK
OET_PROBE_CAMERA_NV21 /run/oet-camera.nv21
OET_PROBE_CAMERA width=1920 height=1080 bits=12 stride=2880 mean=918.0 min=272 max=4095
```

The NV21 frame was pulled to the host (3110400 bytes) and converted to PNG. It shows a sharp, correctly
coloured, wide-angle view of the room: a concrete-block wall and a pipe. The PNG is not committed, because it shows the user's room.

## oetd

- Kind: input (stream)
- `get`: `{ "streaming": bool, "fps": float, "width": 1920, "height": 1080 }`
- `set`: `snapshot` (NV21 or JPEG later), `stream on|off`
- Screen tile: the live stream on the VO video layer under `/dev/fb1` (to be built in phase 4), with the fps shown in the tile

## Known limits

- 23.3 fps measured against 25 configured; the VTS against the real 27 MHz PLL setup has not been checked
  (spec UNKNOWN 1: the clock the PLL values assume).
- Colour comes from the fixed AE/AWB and the CCM in oet-hwd. Auto exposure has not been validated, and the bright
  light source on the left saturates.
- The RAW12 pixel statistics assume LSB-first packing (`ponytail:` comment in `tools/oet-probe/src/main.rs`).
