# OpenIPC Upstream Contribution Package — Uniview OET-213H (`hi3516cv500`)

This document prepares the upstream contribution of the **Uniview OET-213H** (`Hi3516CV500` smart access-control / video intercom terminal) port to the [OpenIPC](https://github.com/OpenIPC) organization.

It contains:
1. A **Compliance Audit** against OpenIPC's upstream PR rules (clean-room source, zero vendor blobs, zero `LD_PRELOAD`, Device Tree over runtime scripts).
2. A **Phased PR Roadmap** split across the exact OpenIPC repositories (`OpenIPC/openhisilicon`, `OpenIPC/linux`, `OpenIPC/firmware`, `OpenIPC/builder`).
3. **Copy-paste ready drafts** (in English) for:
   - The initial **GitHub Discussion / Issue** in `OpenIPC/firmware` to align with maintainers before opening large PRs.
   - The **Quick-Win PR #1** (`hifb` kernel stack buffer overflow fix) for `OpenIPC/openhisilicon`.

---

## 1. OpenIPC Upstream Compliance Audit

OpenIPC enforces strict upstream gates (`pr_compliance_checklist.yaml`):
- **No precompiled vendor blobs** without buildable source.
- **No `LD_PRELOAD` hacks**.
- **Device Tree (`.dts`) over custom runtime init/load scripts** wherever the kernel supports it.
- **Reproducible from-source Buildroot builds** (no external private rootfs overlays).

| Component | Local Path (`oet213h-openipc`) | Upstream Target | Clean-Room Status | Action Required Before Upstream PR |
| --- | --- | --- | --- | --- |
| `hifb` proc-write stack overflow fix | `br-ext-oet213h/package/oet-s543-media/0001-hifb-clamp-proc-write-memset.patch` | `OpenIPC/openhisilicon` | **100% Ready** (1-line C fix) | Open PR directly against `kernel/hifb/hi3516cv500/hifb_main.c`. |
| SC2310 `sys_config` empty-token fix | `br-ext-oet213h/imported/tools/firmware/patches/sc2310-linear24/0005-hi3516cv500-sys-config-sc2310-empty-token.patch` | `OpenIPC/openhisilicon` | **100% Ready** (C patch) | Open PR alongside or right after PR #1. |
| Board Device Tree (UART4 pinctrl, GT911 IRQ, FEMAC, HIMCI, xHCI, RTC) | `br-ext-oet213h/imported/board/uniview/oet213h/reproducible/ram-boot.dtsi` + `kernel.patch` | `OpenIPC/linux` | **Ready after DTS split** | Extract `ram-boot.dtsi` into a standalone `arch/arm/boot/dts/hi3516cv500-uniview-oet213h.dts` inheriting `hi3516cv500-demb.dtsi` (remove RAM-boot `bootargs` hardcoding). |
| Clean-room MIPI-DSI 7" 600×1024 FB driver (`oet_fb.ko`) | `br-ext-oet213h/imported/kernel/oet_fb.c` | `OpenIPC/firmware` (or `OpenIPC/linux`) | **100% Clean-Room GPL-2.0** | Package as an optional Buildroot kernel-module package or board driver. |
| Clean-room SC2310 I²C0 init bridge (`oet_isp_i2c.ko`) | `br-ext-oet213h/imported/kernel/oet_isp_i2c.c` + `oet_isp_i2c_batch.h` | `OpenIPC/openhisilicon` / `OpenIPC/firmware` | **100% Clean-Room GPL-2.0** | Submit as SC2310 linear24 sensor init helper for `hi3516cv500`. |
| Buildroot external & `oet-s543-*` packages | `br-ext-oet213h/package/oet-s543-*` | `OpenIPC/firmware` + `OpenIPC/builder` | **Needs packaging cleanup** | Currently uses offline `file://` URI for `hisilicon-opensdk-916e7677546120a275cad09a578df35f419293be.tar.gz` and CI `release-os.yml` overlays a cached `reference-rootfs.cpio`. Upstream PR must use OpenIPC's standard Buildroot download site and build 100% from source. |
| Hardware specs & reverse-engineering docs | `docs/spec/INDEX.md`, `docs/spec/peripherals/`, `docs/spec/cleanroom/` | `OpenIPC/wiki` / `OpenIPC/firmware` | **100% Clean-Room Docs** | Link directly from the OpenIPC Wiki / Supported Hardware table. |
| L2 Hardware Daemon (`oetd`) & L3 Apps | `oetd/` | Community Showcase / External | **Out of scope for core firmware** | Keep `oetd` in `bdherouville/oet213h-openipc` as an optional L2 userspace daemon; reference in the Discussion. |

---

## 2. Phased Upstream PR Roadmap

1. **Step 0 — Maintainer Alignment (Do First):**
   Open a Discussion / Proposal in `OpenIPC/firmware` using the draft in **Section 3** below so maintainers confirm the preferred repo placement for `oet_fb` (MIPI-DSI panel) and the `uniview_oet213h` board profile.
2. **PR #1 (Quick Win) — `OpenIPC/openhisilicon`:**
   Submit `0001-hifb-clamp-proc-write-memset.patch` (kernel stack buffer overflow fix in `hifb_proc_write`) + `0005-hi3516cv500-sys-config-sc2310-empty-token.patch` using the draft in **Section 4**.
3. **PR #2 — `OpenIPC/linux`:**
   Submit `arch/arm/boot/dts/hi3516cv500-uniview-oet213h.dts` with:
   - `pinctrl-single` for UART4 (`0x111f0000`, RFID/Buzzer/LED MCU at 19200 8N1)
   - Goodix GT911 touchscreen on I²C3 (`0x5d`) with edge-falling IRQ on `gpio_chip2` line 3 (`GPIO19`)
   - Verified `hi3516cv500` peripheral enablement (FEMAC RMII, HIMCI eMMC, xHCI USB + Cypress hub, `hibvt_rtc`).
4. **PR #3 — `OpenIPC/firmware` + `OpenIPC/builder`:**
   Add the `uniview_oet213h_hi3516cv500` board profile building 100% from source via `OpenIPC/openhisilicon` + `oet_fb` + `oet_isp_i2c` (zero vendor blobs, zero `reference-rootfs.cpio`).
5. **PR #4 — `OpenIPC/wiki` (Supported Hardware):**
   Add the Uniview OET-213H hardware page with pinout, UART/U-Boot RAM-boot recovery instructions, and links to the clean-room specs and `oetd`.

---

## 3. Copy-Paste Draft: `OpenIPC/firmware` Discussion / Proposal

> **Where to post:** `https://github.com/OpenIPC/firmware/discussions/new?category=ideas` (or `OpenIPC/firmware/issues/new` if Discussions are disabled).
>
> **Title:** `[Hardware Support] Uniview OET-213H (Hi3516CV500) — Complete Open-Source Port (MIPI-DSI 7", GT911, SC2310, Audio, RFID, eMMC)`

```markdown
### Summary

I have completed a full open-source Linux + OpenHisilicon port for the **Uniview OET-213H** (HiSilicon `Hi3516CV500` access-control / video intercom terminal) and would like to align with OpenIPC maintainers on the best way to upstream the reusable hardware pieces (security fix, DTS, clean-room drivers, and board profile).

Public repository (clean-room, MIT/GPL-2.0):
- **OS & Platform (L1/L2):** https://github.com/bdherouville/oet213h-openipc (release `os-v1.3.0`, see `docs/screenshots/` for hardware & default UI screenshots)

---

### Hardware Overview

| Component | Details |
| --- | --- |
| **SoC** | HiSilicon `Hi3516CV500` (ARMv7 Cortex-A7, 512 MB RAM, 64 MB MMZ) |
| **Storage** | 3.69 GiB eMMC (`004GA0`, HIMCI `0x10100000`) |
| **Display** | 7" 600×1024 portrait MIPI-DSI panel (VO/hifb `0x11440000`, MIPI-TX `0x11270000`, `rst_lcd` GPIO25, backlight GPIO67) |
| **Touchscreen** | Goodix GT911 (I²C3 `0x5d`, IRQ GPIO19 / `GPIO2_3`, reset GPIO51) |
| **Camera** | SmartSens SC2310 (I²C0 `0x30`, MIPI-RX `0x113a0000`, 1080p@30fps RAW10) |
| **Audio** | Internal HiSilicon acodec (MPP AI/AO) + speaker amp enable GPIO50 |
| **Network** | 100M Ethernet FEMAC (`0x10010000`, RMII PHY `0x001cc816`) + optional USB Wi-Fi (`wifi_pwr_en` GPIO18) |
| **USB** | xHCI (`0x100e0000`) + 4-port Cypress hub (`04b4:6570`, power GPIO87) |
| **Card Reader / MCU** | UART4 (`0x120a4000`, 19200 8N1) — RFID UID frames, RGB status LED, buzzer |
| **Access-Control I/O** | Lock relay (GPIO3), Exit button (GPIO38), Door contact (GPIO29), White/IR LEDs (GPIO55/GPIO54), RTC (`hibvt_rtc`), SoC T-sensor |

All 18 primary peripherals are hardware-verified and documented in `docs/spec/INDEX.md`.

---

### Proposed Upstream Contributions (Clean-Room, Zero Vendor Blobs)

To respect OpenIPC's modular repo layout and PR compliance rules (zero precompiled vendor blobs, zero `LD_PRELOAD`, Device Tree over runtime scripts), I propose splitting the upstream work into 4 focused PRs:

1. **`OpenIPC/openhisilicon` (Ready now):**
   - **Security fix:** `0001-hifb-clamp-proc-write-memset.patch` — fixes a kernel stack buffer overflow in `kernel/hifb/hi3516cv500/hifb_main.c` (`hifb_proc_write()` copies at most `len` bytes into `tmp_buf` but `osal_memset()` zeroes `count` bytes).
   - **Sensor fix:** `0005-hi3516cv500-sys-config-sc2310-empty-token.patch` — fixes `sys_config` SC2310 parsing.
2. **`OpenIPC/linux`:**
   - Standalone Device Tree `arch/arm/boot/dts/hi3516cv500-uniview-oet213h.dts` (UART4 `pinctrl-single` for the reader MCU, GT911 I²C3 IRQ on `gpio_chip2`, FEMAC, HIMCI, xHCI, RTC).
3. **`OpenIPC/firmware`:**
   - Clean-room GPL-2.0 kernel modules:
     - `oet_fb.c`: MIPI-DSI 600×1024 portrait panel init + `/dev/fb1` ARGB1555 framebuffer on Hi3516CV500 VO/hifb.
     - `oet_isp_i2c.c`: Clean-room SC2310 I²C0 register init bridge.
4. **`OpenIPC/builder` & Wiki:**
   - 100% from-source Buildroot board profile (`uniview_oet213h_hi3516cv500`) — note that my current external CI uses a local Buildroot cache for fast iteration, so the upstream PR will be adapted to build strictly from upstream OpenIPC sources.
   - Wiki hardware documentation page (pinout, GPIO table, safe RAM-boot instructions without touching stock U-Boot/eMMC).

### Questions for Maintainers

1. Are you interested in accepting a `uniview_oet213h` (`hi3516cv500`) board profile with MIPI-DSI display & GT911 touch support?
2. Should `oet_fb.c` (MIPI-DSI panel driver) and `oet_isp_i2c.c` live in `OpenIPC/firmware` (as Buildroot kernel-module packages) or directly in `OpenIPC/openhisilicon` / `OpenIPC/linux`?
3. Can I go ahead and open PR #1 (`hifb` stack overflow fix + SC2310 `sys_config` patch) against `OpenIPC/openhisilicon` right away?
```

---

## 4. Copy-Paste Draft: Quick-Win PR #1 (`OpenIPC/openhisilicon`)

> **Target repo:** `https://github.com/OpenIPC/openhisilicon` (or the upstream `hisilicon-opensdk` fork used by OpenIPC)
>
> **Branch name:** `fix/hi3516cv500-hifb-proc-write-overflow`
>
> **Title:** `hifb (hi3516cv500): clamp osal_memset length in hifb_proc_write to prevent stack overflow`

```markdown
### Description

In `kernel/hifb/hi3516cv500/hifb_main.c`, `hifb_proc_write()` copies at most `len` bytes (`<= TMP_BUF_LEN`) from userspace into the stack buffer `tmp_buf`, but then clears the buffer using the unclamped caller length `count`:

```c
osal_memset((void *)tmp_buf, 0, count);
```

Writing more than `TMP_BUF_LEN` bytes to `/proc/umap/hifbN` overwrites the kernel stack.

### Fix

Use `len` instead of `count`:

```diff
--- a/kernel/hifb/hi3516cv500/hifb_main.c
+++ b/kernel/hifb/hi3516cv500/hifb_main.c
@@ -9171,7 +9171,7 @@
     }
 
     hifb_parse_proccmd(s, par->layer_id, (hi_char *)tmp_buf);
-    osal_memset((void *)tmp_buf, 0, count);
+    osal_memset((void *)tmp_buf, 0, len);
 #endif
     return count;
 }
```

### Verification

- Compiled and boot-tested on Hi3516CV500 (Uniview OET-213H) with `open_hifb.ko` driving a 600×1024 MIPI-DSI framebuffer (`/dev/fb1`).
- Verified `/proc/umap/hifb0` / `hifb1` writes no longer risk stack corruption.
```
