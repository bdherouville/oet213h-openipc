# Camera (`camera`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | SmartSens SC2310, 1920×1080, 12-bit Bayer (RGGB, inferred), wide-angle lens | measured (chip ID 0x23/0x11); spec [cleanroom/sc2310-init.md](../cleanroom/sc2310-init.md) |
| Control bus | I²C0 `0x120b0000`, 7-bit address 0x30, 16-bit register addresses | measured |
| Data bus | MIPI CSI-2 RX dev 0, lane divide 2+2, lanes {0,2}, RAW12 | measured (`/proc/umap/mipi_rx`) |
| Clock | 27 MHz, set by `open_sys_config sensors=sns0=sc2310_linear_1080p25_raw12_27m` | `/usr/sbin/oet-camera-start` |
| Mode | linear 1080p at **30 fps** like stock ("SC2310 1080P 30fps"), VTS 1125 at the measured line rate 33750/s; 30.000 fps measured (VI: 30, 0 lost). `OET_SC2310_FPS` and `OET_SC2310_LINE_RATE` override them | spec [cleanroom/sc2310-capture.md](../cleanroom/sc2310-capture.md) §1; measured |

## Linux interface

| Item | Value |
| --- | --- |
| Modules | `open_isp`, `open_vi`, `open_vpss`, `open_mipi_rx`, `oet_isp_i2c` (plus the osal/base/sys stack), loaded at boot by `oet-camera-start` |
| Nodes / API | `/dev/i2c-0`, `/dev/hi_mipi`, `/dev/isp_dev`, `/dev/vi`; MPP `HI_MPI_VI_*`, `HI_MPI_ISP_*` through `/opt/oet-camera` |
| Sensor init | `tools/oet-probe/csrc/sc2310_public_mode.h`, 163 writes. It was written by the clean-room implementer from [cleanroom/sc2310-init.md](../cleanroom/sc2310-init.md), which REA derived from the stock `libsns_sc2310.so` (sha256 `a0a76af3…`). No vendor code or binary is shipped |
| Pipeline | sensor ID → MIPI RX0 attr → VB/SYS → VI dev 0 (MIPI, 1Mux) → pipe 0 offline, ISP **not** bypassed → raw dump → ISP → VI chn 0 NV21 |
| 3A | `oet-probe camera` (default): SDK AE (`hisi_ae_lib`) and AWB (`hisi_awb_lib`) with SC2310 callbacks in `tools/oet-probe/csrc/sc2310_3a.h`, written by the clean-room implementer from [cleanroom/sc2310-capture.md](../cleanroom/sc2310-capture.md); the probe writes the exposure and gain registers itself over `/dev/i2c-0` (the `oet_isp_i2c` bridge only accepts the old fixed ranges). `--fixed` keeps the earlier fixed AE/AWB from oet-hwd |

Without the ISP back end the offline pipe drops every frame (attempt 2: `IntCnt 35, LostFrame 33`, `GetPipeFrame` rc `0xa010800e`).

## Smoke test

```sh
tools/oet run "cd /run; TMPDIR=/run /run/oet-probe camera"    # frame saved to /run/oet-camera.nv21
# host: pull it with nc, then  ffmpeg -f rawvideo -pix_fmt nv21 -s 1920x1080 -i oet-camera.nv21 -frames:v 1 out.png
```

## Evidence

### 30 fps, 2026-10-25 (first probe run after a cold boot)

Cold boot of `oet213h-ram-media.uImage` after a power cycle (boot_id `9128340f-69bd-4faa-856a-97a40e794316`, `OET_MEDIA ok`):

```text
OET_CAM ae_attr op=0 mode=1 compensation=56 exptime=30..1941778 again=1024..44224 dgain=1024..32640 ispdgain=1024..2048 antiflicker=0 hmax_ns_or_us=29629 line_rate=33750 vts=1125
OET_CAM cadence frames=250 window_s=8.300 pts_fps=30.000 max_gap_us=33335 gaps_over_60ms=0
OET_CAM sensor_read rc=0 320e=0x04 320f=0x65 vts=1125 3e00=0x00 3e01=0x56 3e02=0x30 expo_half_lines=1379 3e06=0x00 3e07=0x80 3e08=0x03 3e09=0x40
OET_CAM vi_pipe_status rc=0x00000000 enable=1 int_cnt=263 fps=30 lost=0 vb_fail=0 size=1920x1080
OET_SC2310_FPS crg_ok=1 sns0_sel=0xa sns0_mhz=27 vts=1125 expected_vts=1125 expo=1379 expo_max=2244 stretch=0 pts_fps=30.000 vi_fps=30 lost=0 pts_gaps=0 measured_line_rate=33750 vts_for_25fps=1349
OET_CAM OK
OET_PROBE_CAMERA width=1920 height=1080 bits=12 stride=2880 mean=697.8 min=248 max=4095 ae=sdk
```

### Auto AE/AWB, 2026-10-25

Same boot as below (boot_id `69f85cdf-9121-4ece-8646-03cf35540783`, cold boot of `oet213h-ram-media.uImage`), several probe runs
later. Probe sha256 `80ed4823…`, plus the camera2 I2C scan diagnostic. `tools/oet run "cd /run; TMPDIR=/run /run/oet-probe camera"`:

```text
OET_CAM ae_attr op=0 mode=1 compensation=56 exptime=30..1940398 again=1024..44224 dgain=1024..32640 ispdgain=1024..2048 antiflicker=0 hmax_ns_or_us=29607 line_rate=33780 vts=1351
OET_CAM isp_started_sdk_ae_awb rc=0x00000000
OET_CAM cadence frames=250 window_s=9.967 pts_fps=24.981 max_gap_us=40031 gaps_over_60ms=0
OET_CAM awb index=250 rc=0x00000000 gains=338,256,256,587 temp=3205 saturation=128 ccm=01ce,80b8,8016,8092,01d8,8046,0001,8104,0203
OET_CRG_SENSOR_CLOCK reg=0x120100f0 value=0x00000869 sns0_cken=1 sns0_rst=0 sns0_sel=0xa sns0_mhz=27 sns1_cken=1 sns1_rst=0 sns1_sel=0x8 sns1_mhz=37.125
OET_CAM sensor_read rc=0 320e=0x05 320f=0x47 vts=1351 3e00=0x00 3e01=0x60 3e02=0x10 expo_half_lines=1537 3e06=0x00 3e07=0x80 3e08=0x03 3e09=0x40
OET_CAM vi_pipe_status rc=0x00000000 enable=1 int_cnt=261 fps=25 lost=0 vb_fail=0 size=1920x1080
OET_SC2310_FPS crg_ok=1 sns0_sel=0xa sns0_mhz=27 vts=1351 expected_vts=1351 expo=1537 expo_max=2696 stretch=0 pts_fps=24.981 vi_fps=25 lost=0 pts_gaps=0 measured_line_rate=33750 vts_for_25fps=1350
OET_CAM OK
OET_PROBE_CAMERA width=1920 height=1080 bits=12 stride=2880 mean=658.3 min=257 max=4095 ae=sdk
```

The pulled NV21 frame is sharp. It is darker and more contrasted than with the fixed AE (RAW mean 658 against 918), and slightly cool.
The direct light source still clips.

The 23.33 fps of the first run came from the reference fixed path. Clock, VTS latch and integration are all correct, and the new path
holds 25 fps. The old figure was not a sensor-timing fault.

### First enablement, fixed AE/AWB, 2026-10-24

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
- `get`: `{"streaming":bool,"fps":float,"width":1920,"height":1080,"antiflicker":50|60|0}` (oetd/src/backend/camera.rs:25)
- `set`: `stream on|off` (or bare `on|off`), `antiflicker 50|60|off|cycle` (camera.rs:76-92). No snapshot.
- Screen tile: the live stream on the VO video layer under `/dev/fb1` (to be built in phase 4), with the fps shown in the tile

## Known limits

- The default line rate is the measured 33750/s, not the spec's 33780; `OET_SC2310_LINE_RATE` is the calibration knob.
- AWB settles on 3205 K with a slight cool cast; the CCM count (4 versus 7) and the Bayer order (BGGR versus the spec's inferred RGGB) are switchable (`OET_AWB_CCM_TABLES`, `OET_BAYER`) but have not been compared yet. The bright
  light source on the left saturates.
- The RAW12 pixel statistics assume LSB-first packing (`ponytail:` comment in `tools/oet-probe/src/main.rs`).
