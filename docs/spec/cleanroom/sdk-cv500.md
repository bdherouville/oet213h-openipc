# Hi3516CV500 MPP SDK tree: clean-room functional specification

Dirty-side specification. It holds facts, register offsets, bit fields, sequences, enum meanings,
error-code meanings and API contracts, written in our own words. It contains no copied code and
no copied comments. Every fact cites `sdk:<path>:<line>`, where the path is relative to the root of
the analysed tree. **Inferred** marks a conclusion drawn from cited facts rather than read
directly. **Not in the SDK** means the tree does not establish it.

## 0. Provenance

| Item | Value |
| --- | --- |
| Repository | https://github.com/TekuConcept/HI3516CV500-SDK |
| Commit | `f77636f2d7b025a97fd53231689c99e285678431` (2021-05-12, single commit "Dev Checkpoint 202105120058", shallow clone) |
| Stated purpose | "Contributions and SDK source code for the HiSilicon HI3516CV500 chip" (`sdk:README.md:2`). There is no LICENSE or COPYING file at any level. |
| Files | 1159 tracked files: 520 `.c`, 396 `.h`, 196 `.S`, 32 `.txt` |

The tree mixes four kinds of material. Facts below name the kind they come from.

| Kind | Where | Licence or origin statement |
| --- | --- | --- |
| A. HiSilicon open-source kernel drivers, real C source | `sdk/drivers/hi_pwm`, `hi_mipi_tx`, `hi_mipi_rx`, `hifb`, `sys_config`, `hi_osal`, `hi_sensor_i2c`, `hi_sensor_spi`, `hi_piris` | HiSilicon copyright headers; `MODULE_LICENSE("GPL")` (for example `sdk:drivers/hi_pwm/pwm.c:1`, `sdk:drivers/hi_mipi_tx/mipi_tx_init.c:74`); hifb carries a GPL-2.0+ notice (`sdk:drivers/hifb/hifb_main.c:1`) |
| B. HiSilicon proprietary closed modules, as disassembly | `sdk/drivers/hi3516cv500_{vo,vpss,vi,tde,gdc,vgs,isp,sys,base,...}/*.S` plus `*.info.txt` (ELF section, symbol and relocation dumps); `sdk/libraries/*/*.S` (user-space libraries) | each module's `*_init.c` says `MODULE_LICENSE("Proprietary")` (for example `sdk:drivers/hi3516cv500_vo/vo_init.c:80`). The `.S` files are full ARM listings with relocations and the complete read-only data of the vendor objects. 343 `.c` files next to them are zero-byte placeholders. |
| C. Third-party reconstructions (decompilation) | `sdk/libraries/mpi/*.c` and `re_*.h`, `sdk/libraries/hiae/*.c`, `sdk/bootrom/bootrom-re/*`, parts of `sdk/fastburn/fastboot` | 84 files say "Reverse Engineered by TekuConcept" or "Created by TekuConcept" (for example `sdk:libraries/mpi/mpi_vo.c:2`, `sdk:bootrom/bootrom-re/bootloader.c:2`). No licence is stated. |
| D. HiSilicon public headers and U-Boot-derived code | `sdk/common/*.h`, `sdk/libraries/include/*.h`; `sdk/fastburn/fastboot/Source/ddr_training*.c` | headers carry HiSilicon copyright; the DDR-training code carries a GPL-2.0+ notice (`sdk:fastburn/fastboot/Source/ddr_training.c:1`) |

Read only: nothing in the tree was built, run, sourced or imported.

## 1. Lights: PWM pad function and PWM controller (open question 1)

### 1.1 Pad function for 0x111F0024 and 0x111F0028: not in the SDK

- The PWM driver programs only the controller registers. It writes no pad and no clock register
  (`sdk:drivers/hi_pwm/pwm.c:417`, `sdk:drivers/hi_pwm/pwm.c:484`). Its device-tree match is
  `hisilicon,pwm` (`sdk:drivers/hi_pwm/pwm.c:502`).
- The board pin-mux module (`sys_config`) configures I2C, SPI, VI, VO, MIPI-TX, HDMI, I2S and
  the amplifier GPIO, never a PWM pad (`sdk:drivers/sys_config/sys_config.c:367`–`638`, the
  `pinmux()` list at `sdk:drivers/sys_config/sys_config.c:649`).
- The only pad in the 0x111F0000 block that the tree names near these offsets is
  0x111F002C = `IOCFG_REG62`, named `SVB_PWM`, which the boot register table sets to 0x600
  (`sdk:fastburn/fastboot/Source/main.c:37`). By the same numbering (0x111F0008 is REG53,
  `sdk:fastburn/fastboot/Source/main.c:261`), 0x111F0024 is REG60 and 0x111F0028 is REG61
  (inferred). Their function list is not in the SDK.
- **Caution, inferred:** `SVB_PWM` drives the core-voltage regulator (the PMC/SVB control at
  0x120300B0 is written in the same table, `sdk:fastburn/fastboot/Source/main.c:38`). Never
  write pad 0x111F002C.
- The PWM clock gate is in CRG `PERI_CRG111` at 0x120101BC (`sdk:bootrom/bootrom-re/regmap-crg.h:69`).
  The board module has a disabled line that would write 0x01802882 there
  (`sdk:drivers/sys_config/sys_config.c:257`). Its bit layout is not in the SDK.

### 1.2 PWM controller at 0x12070000

Base 0x12070000, mapped size 0x100 (`sdk:drivers/hi_pwm/pwm_arch.h:19`, `sdk:drivers/hi_pwm/pwm.c:417`).
The driver knows 8 channel numbers (`sdk:drivers/hi_pwm/pwm_arch.h:20`). Channels are 0x20 apart:

| Offset in a channel | Name in our words | Meaning | Source |
| --- | --- | --- | --- |
| +0x00 | CFG0 | period, in PWM input-clock cycles | `sdk:drivers/hi_pwm/pwm.c:47`, `:175` |
| +0x04 | CFG1 | high time (duty), same unit | `sdk:drivers/hi_pwm/pwm.c:48` |
| +0x08 | CFG2 | number of pulses to output; the driver always writes 10 | `sdk:drivers/hi_pwm/pwm.c:49` |
| +0x0C | CTRL | bit 0 = enable; bit 2 = keep outputting forever (ignore CFG2) | `sdk:drivers/hi_pwm/pwm.c:50`, `:179` |
| +0x10, +0x14, +0x18 | STATE0..2 | read-only status (contents not described) | `sdk:drivers/hi_pwm/pwm.c:51`–`53` |

Channel bases: PWM0 +0x00, PWM1 +0x20, PWM2 +0x40, PWM4 +0x80, PWM5 +0xA0, PWM6 +0xC0, PWM7 +0xE0
(`sdk:drivers/hi_pwm/pwm.c:47`–`101`). The driver maps PWM3 onto the PWM1 offsets
(`sdk:drivers/hi_pwm/pwm.c:71`), which looks like a vendor bug; +0x60 is presumably PWM3
(inferred).

Enable sequence (`sdk:drivers/hi_pwm/pwm.c:170`–`180`): write CTRL = 0; write CFG0 = period,
CFG1 = duty, CFG2 = pulse count; write CTRL = 0x5 for continuous output. Disable: CTRL = 0
(`sdk:drivers/hi_pwm/pwm.c:133`). User interface: misc device `pwm`, ioctl 0x01 = write
{channel u8, duty u32, period u32, enable u8}; ioctl 0x03 = read, which does nothing
(`sdk:drivers/hi_pwm/pwm.h:18`–`27`, `sdk:drivers/hi_pwm/pwm.c:294`–`321`).

This matches what the board showed (0x0 = 0xBB8, 0x4 = 0x5DC, 0xC = 0x5; PWM1 at +0x20). So our
register use is right, and the open part is only the pad function.

## 2. VO, hifb and MIPI-TX: camera on V0 with the framebuffer on GFX0 (open question 2)

### 2.1 What is in the tree

| Module | Form | Source |
| --- | --- | --- |
| `hi3516cv500_vo.ko` (VO device, video layer, channels, graphics binding) | proprietary, disassembly only | `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:1`; probe matches `hisilicon,hisi-vo` (`sdk:drivers/hi3516cv500_vo/vo_init.c:64`) |
| `hi_mipi_tx.ko` (DSI host and D-PHY) | GPL source | `sdk:drivers/hi_mipi_tx/*`; matches `hisilicon,hisi-mipi_tx` (`sdk:drivers/hi_mipi_tx/mipi_tx_init.c:54`) |
| `hifb.ko` (Linux fbdev over the VO graphics layers) | GPL source | `sdk:drivers/hifb/*` |
| `libmpi` VO calls | reconstruction (C) | `sdk:libraries/mpi/mpi_vo.c` |
| Panel init sequence for a 600×1024 DSI panel | **not in the SDK** | — |

### 2.2 Capabilities (CV500)

- One physical VO device (DHD0, id 0), one video layer (id 0), one graphics layer, up to 4 VO
  channels (`sdk:common/hi_defines.h:347`–`357`). The VO driver rejects any device or video layer
  other than 0 with 0xA00F8001 (VO module, invalid device id) (`sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:29720`–`29736`).
- Hardware layer numbering used by the graphics driver: VHD0 = 0, GFX0 = 3, GFX3 = 6 (hardware
  cursor) (`sdk:drivers/hifb/hifb_def.h:127`–`143`).
- Interface bits: LCD = 1<<6, MIPI = 1<<14, MIPI slave = 1<<15 (`sdk:common/hi_comm_vo.h:172`, `:180`–`181`).
- Built-in MIPI timings are 720×1280@60 and 1080×1920@60 only; anything else, including
  600×1024, uses `VO_OUTPUT_USER` (`sdk:common/hi_comm_vo.h:235`–`238`) with an explicit
  `VO_SYNC_INFO_S` (`sdk:common/hi_comm_vo.h:289`) and a `VO_USER_INTFSYNC_INFO_S`: clock source
  PLL {fbdiv, frac, refdiv, postdiv1, postdiv2} or LCD master clock divider, plus pre-divider,
  device divider and clock inversion (`sdk:common/hi_comm_vo.h:422`–`452`).
- VO channel rotation exists (`sdk:common/mpi_vo.h:121`) and is done by the VGS engine, so it
  needs the VGS module loaded ("can't get VGS export function" error,
  `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:1320`; `VouChnDoRotationByVgs`,
  `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:212`). It is refused in multi-partition mode
  (`sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:1299`).

### 2.3 Does loading or enabling VO reset what U-Boot set up?

- **MIPI-TX module load: yes, unless `smooth=1`.** At probe the driver enables the MIPI-TX bus
  clock (CRG 0x1201010C bit 0), and asserts then releases the controller soft reset (bit 1) **only
  when the module parameter `smooth` is 0**, which is the default. Then it sets the reference clock
  bit (bit 2) (`sdk:drivers/hi_mipi_tx/mipi_tx_hal.c:33`, `:1083`–`1104`;
  `sdk:drivers/hi_mipi_tx/mipi_tx_init.c:23`, `:68`). Load it with `smooth=1`, or do not load it,
  to keep U-Boot's panel.
- **MIPI-TX enable/disable ioctls reset the PHY:** both toggle PWR_UP (+0x04) 0→1 and PHY_RSTZ
  (+0xA0) 0xD→0xF (`sdk:drivers/hi_mipi_tx/mipi_tx_hal.c:971`–`980`, `:1026`–`1057`). Enable also
  writes OPERATION_MODE (+0x208) = 0x80150000 and LPCLK_CTRL (+0x94) = 1, and clears MODE_CFG
  (+0x34) to video mode. Disable puts it back to command mode.
- **VO device enable keeps U-Boot's timing.** `VouEnable` first requires that the public attribute was
  set ("doesn't configured" error otherwise, `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:1177`).
  It then reads the hardware enable bit. If the device is already running, it logs "has
  enabled in uboot" at info level and **skips** the clock and timing programming (`VOU_DRV_SetDevClk`
  and `VO_DRV_Open`). Either way it then sets the enable and marks the device enabled
  (`sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:8963`–`9070`, string at `:1181`).
- **VO module init touches only video layer 0:** the default-setting routine sets layer 0 global
  alpha 255, configures its horizontal filter, binds layers to devices, clears all interrupt
  status, **disables layer 0 (VHD0)** and sets its data format. It does not touch the device
  timing or GFX0 (`sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:29662`–`29716`). Which caller runs it,
  and under which flag, is UNKNOWN (`VO_Init` is reached through a function table,
  `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:5431`).

### 2.4 Sequence to put the camera on V0 under the framebuffer (inferred from 2.2 and 2.3)

1. Load `hi_osal`, base, `sys_config`, sys, VI/ISP/VPSS (as now), then `hi3516cv500_vo.ko`.
   Load VGS only if VO rotation will be used. Load `hi_mipi_tx.ko` only with `smooth=1`, or not at all.
2. `HI_MPI_SYS_Init` (already done by the camera path).
3. `HI_MPI_VO_SetPubAttr(0, {bg, MIPI, VO_OUTPUT_USER, sync})` with the panel's real timing.
   Read the timing from the MIPI-TX registers U-Boot left behind (2.5).
4. `HI_MPI_VO_SetUserIntfSyncInfo(0, …)` (the driver insists on it for USER sync, string at
   `sdk:drivers/hi3516cv500_vo/hi3516cv500_vo.S:1173`), then `HI_MPI_VO_Enable(0)`. Because U-Boot
   has the device enabled, timing and clock stay as they are (2.3).
5. `HI_MPI_VO_SetVideoLayerAttr(0, …)` and `HI_MPI_VO_EnableVideoLayer(0)`, then
   `SetChnAttr`/`EnableChn` and `HI_MPI_SYS_Bind(VPSS → VO)`. The API list is at
   `sdk:common/mpi_vo.h:21`–`113`.
6. Graphics stays on GFX0 (hifb `fb0` or our own fb driver). Binding is via
   `HI_MPI_VO_BindGraphicLayer` (`sdk:common/mpi_vo.h:147`).

Whether `/dev/fb1` on our image is GFX0 or GFX3 (cursor), and the panel's DSI command list, are
UNKNOWN from the SDK.

### 2.5 MIPI-TX register map (base 0x11270000, IRQ 120)

Base, size and IRQ: `sdk:drivers/hi_mipi_tx/mipi_tx_hal.c:28`–`31`. Layout (`sdk:drivers/hi_mipi_tx/mipi_tx_reg.h:1017`–`1078`),
for reading back U-Boot's configuration:

| Offset | Register | Offset | Register |
| --- | --- | --- | --- |
| 0x04 | PWR_UP | 0x50 | VID_HLINE_TIME |
| 0x08 | CLKMGR_CFG | 0x54 / 0x58 / 0x5C | VID_VSA / VBP / VFP lines |
| 0x10 | COLOR_CODING | 0x60 | VID_VACTIVE_LINES |
| 0x34 | MODE_CFG (0 = video) | 0x68 | CMD_MODE_CFG |
| 0x38 | VID_MODE_CFG | 0x6C / 0x70 | generic header / payload (DCS commands) |
| 0x3C | VID_PKT_SIZE (active width) | 0x94 | LPCLK_CTRL |
| 0x48 | VID_HSA_TIME | 0xA0 | PHY_RSTZ |
| 0x4C | VID_HBP_TIME | 0xA4 | PHY_IF_CFG (lane count) |
| 0x208 | OPERATION_MODE | 0x214–0x220 | detected V/H timings (read-only) |

Horizontal times are in lane-byte clocks: time = data_rate_Mbps × pixels × 125 / pixel_clock_kHz
(`sdk:drivers/hi_mipi_tx/mipi_tx_hal.c:583`–`585`). Vertical values are in lines. The user API
(`sdk:common/hi_mipi_tx.h:33`–`102`): ioctl magic 't'; 0x01 set device config {devno, 4 lane ids
(-1 = off), output mode CSI/DSI-video/DSI-command, video mode burst/non-burst-pulses/non-burst-events,
format RGB16/18/24/YUV…, sync {pkt size, hsa, hbp, hline, vsa, vbp, vfp, active lines, eDPI size},
data rate Mbps, pixel clock kHz}; 0x02 send a command; 0x03 enable; 0x04 read; 0x05 disable.

## 3. Rotation: why VI and VPSS rotation produced no frames (open question 3)

### 3.1 Facts

- On CV500, rotation by 90° or 270° in VI and in VPSS is not done by VI or VPSS hardware. It is
  handed to the **GDC** engine. VPSS decides "needs GDC" when LDC, rotation or spread is enabled
  on a channel (`sdk:drivers/hi3516cv500_vpss/hi3516cv500_vpss.S:15645`–`15681`, called only from
  `VPSS_SubmitFrame2Gdc`, `:16149`). VI does the same through `VI_DRV_NeedCallGDCFunction`
  (`sdk:drivers/hi3516cv500_vi/hi3516cv500_vi.S:49735`). Without the GDC module both log "can't get
  GDC export function" (`sdk:drivers/hi3516cv500_vi/hi3516cv500_vi.S:916`,
  `sdk:drivers/hi3516cv500_vpss/hi3516cv500_vpss.S:636`).
- The GDC writes its output into a **video-buffer block taken from the common VB pools at run time**,
  sized for the rotated picture. VI asks for that block in `VI_GetUseVbForGdcOutput` and logs
  "get PMF out blk failed, width, height" at error level on failure
  (`sdk:drivers/hi3516cv500_vi/hi3516cv500_vi.S:41408`–`41460`, string `:1639`). GDC itself logs
  "GetVB fail, size" (`sdk:drivers/hi3516cv500_gdc/hi3516cv500_gdc.S:758`, function at `:10734`).
  The SET call returns 0 because nothing is checked against the pools when rotation is set.
- Block size rule (`sdk:libraries/include/hi_buffer.h:45`–`77`): stride = width rounded up to the
  alignment (default 32, `sdk:common/hi_defines.h:77`), height rounded up to 2, and a YUV420
  semi-planar block = stride × height × 3/2.
- GDC rotation 90/270 requires output width = input height and output height = input width, and
  the same pixel format in and out (`sdk:drivers/hi3516cv500_gdc/hi3516cv500_gdc.S:2400`–`2470`).
- VPSS rotation: the value must be ≤ 3 (0/90/180/270), and it is refused on a compressed channel.
  Only channel 0 supports compression (`sdk:drivers/hi3516cv500_vpss/hi3516cv500_vpss.S:33720`;
  strings `:1165`, `:1166`, `:1185`, `:1186`). Rotation and Rotation-Ex cannot both be on
  (`:603`). Channel depth must be 0..max (`:1178`).
- Rotation-Ex minimum input is 480×360, LDC minimum 640×480 (`sdk:common/hi_defines.h:463`–`473`).

### 3.2 Application to our two attempts (inferred)

| Attempt | Rotated output | Block needed | Our pools (`tools/oet-probe/csrc/cam.c:514`–`518`) | Result |
| --- | --- | --- | --- | --- |
| VI chn rotation 270, 1920×1080 in | 1080×1920 NV21, stride 1088 | 1088 × 1920 × 1.5 = **3 133 440** B | pool 1: 8 × 3 110 400 B (too small by 23 040 B); pool 0: 3 × 4 147 200 B, used by the raw pipe | VI cannot get a GDC output block. Every frame is dropped, so VPSS RecvPic0 = 0. |
| VPSS chn 2 rotation 270, 600×338 out | 338×600, stride 352 | 316 800 B | fits pool 1 | Not explained by block size. Candidates: pool 1 exhausted (VI chn 0, VPSS chn 0 at 1920×1080, chn 2 and the GDC output all compete for 8 blocks), or 338 < 360 (the Rotation-Ex minimum; whether plain rotation uses that minimum is UNKNOWN). |

Next test (one change): add a pool whose block is at least 1088 × 1920 × 3/2 with at least
4 blocks, retry VI rotation 270, and read the MPP log for the two messages above. Read the log
through `/proc/umap/vi`, `/proc/umap/vpss`, `/proc/umap/gdc` and `/proc/umap/vb`. That those proc
files exist on this image is inferred, not checked.

## 4. Watchdog (open question 4): not in the SDK

- Only the base addresses are in the tree: WATCHDOG0 0x12050000, WATCHDOG1 0x12051000
  (`sdk:bootrom/bootrom-re/hi3516cv500-regmap.h:72`–`73`), a kernel-config flag `CONFIG_HI_WDG`
  (`sdk:common/autoconf.h:221`), and a copy of the generic Linux watchdog ioctl header
  (`sdk:libraries/include/watchdog.h:12`–`48`: GETSUPPORT 0, GETSTATUS 1, GETBOOTSTATUS 2,
  SETOPTIONS 4, KEEPALIVE 5, SETTIMEOUT 6, GETTIMEOUT 7; options DISABLECARD 1, ENABLECARD 2).
- No driver, register layout, clock or timeout sequence is in the tree. Use the kernel's own
  watchdog driver and the ARM SP805 documentation, which are public and outside this tree.

## 5. TDE constraints (open question 5)

From the kernel TDE module's rotate path (`TdeOsiQuickRotate`,
`sdk:drivers/hi3516cv500_tde/hi3516cv500_tde.S:5723`):

| Rule | Error | Source |
| --- | --- | --- |
| Source and destination physical addresses must be multiples of 4 | 0xA0648006 (TDE invalid parameter), log "Bitmap address is not aligned" | `…tde.S:6316`–`6325`, string `:469` |
| Source and destination strides must be multiples of 4 | 0xA0648006, log "stride is not aligned" | `…tde.S:6326`–`6332`, string `:470` |
| Each surface's physical range must belong to MMZ (checked by the MMZ owner, `hil_map_mmz_check_phys`) | 0xA0648006, log "Check surface phy addr failed" | `…tde.S:7137`, `:7160`, string `:483` |
| Rectangles must lie inside the surface; width and height 1..65535 | 0xA0648006, log "invalid surface phyaddr or invalid surface size or operation area" | `…tde.S:5740`–`5800`, string `:466` |
| Only the 3 angles 90/180/270 exist (enum 0/1/2) | "enRotateMode error" | `sdk:common/hi_tde_type.h:428`–`433`, string `…tde.S:473` |
| Some formats cannot be rotated (the exact set is not decoded); semi-planar is refused here | "Rotate Operation can not support the format", "doesn't support Semi-plannar" | strings `…tde.S:475`, `:462` |
| Scaling beyond the 1024-pixel line buffer is refused | 0xA064800B | `…tde.S` near the string at `:479` |

The MbBlit path checks that the luma and chroma addresses are non-zero, that the chroma stride is
set, and that the colour format is a macroblock format (strings `…tde.S:530`–`542`, all in
`TdeOsiMbBlit`). TDE error codes: base 0xA0648001; +0 device not open, +2 null pointer,
+5 invalid parameter, +6 not aligned, +7 minification, +8 clip area, +9 job timeout,
+10 unsupported operation (`sdk:common/hi_tde_errcode.h:27`–`42`). ARGB1555 is format 12
(`sdk:common/hi_tde_type.h:58`). Its 1-bit alpha is expanded through `bAlphaExt1555` with
`u8Alpha0`/`u8Alpha1` and capped by `bAlphaMax255` (`sdk:common/hi_tde_type.h:123`–`127`).

This confirms MMZ-only surfaces and 4-byte alignment of address and stride. Our 1200- and
688-byte strides satisfy it.

## 6. Anti-flicker NORMAL vs AUTO (open question 6)

- Enum: NORMAL = 0, AUTO = 1; attribute {enable, frequency in Hz, mode}
  (`sdk:common/hi_comm_isp.h:2034`–`2044`). Sub-flicker {enable, luma difference 0..100}: below
  target + difference, AE keeps the shortest flicker-free exposure; above it, AE may shorten the
  exposure (`sdk:common/hi_comm_isp.h:2046`–`2053`).
- AE integration-time step (`AeCalcAntiflicker2`, `sdk:libraries/hiae/hi_auto_exposure.S:499`–`530`,
  quantiser `:462`–`475`). If anti-flicker is off, the time passes unchanged. In **NORMAL** mode the
  integration time is always rounded down to a whole number of flicker periods, at least one.
  In **AUTO** mode the same rounding applies only while the requested time is at or above an
  internal threshold. Below it (a bright scene) the shorter, unrounded time is used, which
  accepts banding instead of over-exposure. Inferred from the branch structure; the threshold's
  unit is not decoded.
- Convergence time: **not in the SDK.** No time constant is given. It depends on the AE speed and
  tolerance attributes; measure on the device.

## 7. SoC temperature sensor (open question 7)

- Registers in MISC (0x12030000): +0xB4 T-sensor control, +0xB8 status, +0xBC..+0xC8
  temperature records 0..3 (`sdk:bootrom/bootrom-re/regmap-misc.h:44`–`49`). The boot register
  table writes control 0x120300B4 = 0xC0400000 (`sdk:fastburn/fastboot/Source/main.c:39`).
- Formula used by the vendor boot code (GPL), reading record 0 at 0x120300BC
  (`sdk:fastburn/fastboot/Source/ddr_training.c:201`–`202`, `:336`–`352`):
  code = value AND 0x3FF; T(°C) = ((code − 136) × 1704) / 8192 − 40, using an integer right
  shift; the result is clamped to −40..125.
- Ours, (code − 117) × 165 / 798 − 40, reads about 4.10 − 0.00124 × code °C higher than the
  vendor's, so about 3.5 °C higher at code 500 (arithmetic). Replace it with the vendor formula.

## 8. Sensor 2 / I2C1 (open question 8)

| Item | Fact | Source |
| --- | --- | --- |
| I2C1 pads | 0x114F007C = 0x422, 0x114F0080 = 0x522 (function 2) | `sdk:drivers/sys_config/sys_config.c:373`–`377` |
| Shared pads | SPI0 uses the same 0x114F0074..0x80 pads (function 1) | `sdk:drivers/sys_config/sys_config.c:397`–`403` |
| Sensor clock/reset pads | 0x114F006C = 0x461, 0x70 = 0x671 (sensor 0, function 1, inferred); 0x114F0060 = 0x662, 0x64 = 0x672 (function 2; sensor 1, inferred). In BT1120 input mode 0x60/0x64 become function 4 | `sdk:drivers/sys_config/sys_config.c:421`–`428`, `:444`–`448` |
| CRG 0x120100F0 (`PERI_CRG60`, sensor) | sensor 0: bit 0 clock enable, bit 1 reset, bits 5:2 clock select; sensor 1: bit 6 clock enable, bit 7 reset, bits 11:8 clock select | `sdk:drivers/hi_mipi_rx/mipi_rx_hal.c:119`, `:1602`–`1621`, `:1654`–`1679`; `sdk:drivers/sys_config/sys_config.c:115`–`118` |
| Clock-select values | 0 74.25 MHz, 1 72, 2 54, 3 50, 4–6 24, 8 37.125, 9 36, 0xA 27, 0xB 25, 0xC–0xF 12 MHz | `sdk:drivers/sys_config/sys_config.c:159`–`162` |
| Defaults at module load | CRG 0x120100F0 = 0x861 (both clocks on at 37.125 MHz, resets released), then each listed sensor gets its clock select | `sdk:drivers/sys_config/sys_config.c:222`, `:755` |
| Sensor reset | `HI_MIPI_RESET_SENSOR`/`UNRESET_SENSOR(1)` drive CRG bit 7 only. It is a SoC reset output, not a board GPIO. | `sdk:common/hi_mipi.h:237`–`240`; `sdk:drivers/hi_mipi_rx/mipi_rx_hal.c:1654`–`1679` |
| Power enable or board GPIO for sensor 2 | **not in the SDK** | — |

This matches attempts 1–3 in OPEN_QUESTIONS. The SDK offers no further lever for sensor 2.

## 9. Other modules relevant to this board (one line each)

| Module | What the tree gives |
| --- | --- |
| `hi_osal` + `mmz` | GPL source of the OS layer and the MMZ allocator (`mmz=` and `anony=` parameters) (`sdk:drivers/hi_osal/mmz/media-mem.c`) |
| `hi_mipi_rx` | GPL MIPI-CSI receiver: lane setup, sensor clock and reset ioctls, image-size statistics (`sdk:drivers/hi_mipi_rx/mipi_rx_hal.c:1691`) |
| `hi_sensor_i2c` / `hi_sensor_spi` | GPL sensor bus helpers used by the sensor libraries |
| `sys_config` | GPL board pin-mux, clock, QoS and amplifier-unmute (GPIO bank 10, pad 0x111F0034) (`sdk:drivers/sys_config/sys_config.c:770`) |
| `hifb` | GPL fbdev over the VO graphics layers, with a TDE blit path and a `video=` vram parameter |
| `hi3516cv500_vgs` | proprietary (disassembly); needed for VO channel rotation and some VPSS/VI scaling paths |
| `hi3516cv500_gdc` | proprietary (disassembly); needed for VI/VPSS rotation, LDC and spread |
| `hi3516cv500_vpss` / `_vi` / `_isp` / `_sys` / `_base` | proprietary (disassembly) plus reconstructed MPI wrappers (`sdk:libraries/mpi/mpi_vpss.c:644`, rotation ioctl 0x4280502E) |
| `hi3516cv500_tde` | proprietary (disassembly); see section 5 |
| `acodec` / `aio` / `ai` / `ao` | proprietary (disassembly), with reconstructed `mpi_ai.c` and `mpi_ao.c` |
| `bootrom-re` | reconstruction of the mask boot ROM, with an SoC address map (`sdk:bootrom/bootrom-re/hi3516cv500-regmap.h:25`–`107`) |
| `fastburn/fastboot` | DDR and PLL boot register table with register names, and the GPL DDR training and SVB code |
| `hdmi`, `nnie`, `ive`, `venc`/`h264e`/`h265e`/`jpege`, `rgn`, `dis` | present; not relevant to the current bring-up |
