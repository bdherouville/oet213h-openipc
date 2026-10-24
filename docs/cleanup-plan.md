# Cleanup plan (applied 2026-10-24)

Changes from the proposal below, decided during the run:
- `build_ram_admission.py`, `ram-admission-init.sh` and `test_ram_admission.py` **stayed here**.
  They are L1: they compose the only bootable RAM image.
- `hisilicon-hi3516-firmware-re/` moved with `oet-photobooth/` rather than being deleted.
- The reference rootfs was saved as `build/oet213h-reference-rootfs.cpio` before `build/` was purged.
- `br-ext-oet213h/kernel/`, `board/` and `bootloader/` moved whole to `attic/`; no build reads them.
- Still open: 38 `build/` directories owned by root (needs `sudo rm`), and rewording commit 495388ba.

Moved files are under `../oet213h-doorbell/from-openipc/` and
`../oet213h-photobooth/from-openipc/`, each with a `NOTE.md`.

---

The goal is to keep L1 (OS) and L2 (oetd, spec) here and move L3 (apps) and build debris out.
Review it and amend the destinations; then phase 1 runs `git mv` or `mv` exactly as written below.

Legend: **keep** · **→ doorbell** = `../oet213h-doorbell` · **→ photobooth** = `../oet213h-photobooth`
· **ignore** = add to `.gitignore` and leave on disk · **delete** = after your OK · **?** = your call.

## Top level

| Path | Size | Proposal | Why |
| --- | --- | --- | --- |
| `oet-photobooth/` | 434 MB | **→ photobooth**, except `hisilicon-hi3516-firmware-re/` → `docs/reverse-engineering/` **delete** | L3. It also carries its own `AGENTS.md`, `CODEX_START*.md` and `SKILLS.md`, which compete with CLAUDE.md. The firmware RE is an L1 source |
| `build/` (191 dirs, 23 GB) | 23 GB | **ignore** (already ignored); delete everything except `oet213h-platform-cache/` and `oet213h-platform-first/` **delete** | `*-first/second/third/fourth` attempt directories |
| `output-oet213h-appdeps-{first,second,source-first}/` | 3×192 MB | **delete** | app dependency overlays (L3) |
| `output-oet213h-sdk-first/` | 553 MB | **keep** (ignored) | the oetd linker comes from here |
| `locks/oet213h-{ai-deps,media,mqtt,sip}.json` | | **→ doorbell** | app pins |
| `locks/oet213h-platform.json` | | **keep** | used by `configure_platform.py` |
| `screenlog.0` | | **delete** and add `screenlog.*` to `.gitignore` | old screen capture |

## contrib/oet213h/

| Path | Proposal |
| --- | --- |
| `README.md` | **keep**, rewritten down to the platform build only (drop the doorbell and SDK-for-apps sections) |
| `import_platform.py`, `configure_platform.py`, `test_platform.py` | **keep** (L1 build) |
| `sdk.py`, `test_sdk.py`, `cxx_support.py`, `test_cxx_support.py` | **keep** (toolchain for oetd and for apps) |
| `application_deps.py` | **→ photobooth** (L3 dependency overlay) |
| `AI.md`, `build_ai_deps.py`, `test_build_ai_deps.py` | **→ doorbell** |
| `MQTT.md`, `build_mqtt*.py`, `test_build_mqtt*.py` | **→ doorbell** |
| `build_sip*.py`, `test_sip.py`, `test_build_sip_debug.py`, `baresip-oetpcm/`, `build_oetpcm.py`, `test_build_oetpcm.py`, `test_baresip_oetpcm.py` | **→ doorbell** |
| `doorbell_*.py`, `doorbell-media-*.sh`, `test_doorbell_*.py`, `DOORBELL_*_ACCEPTANCE_*.md` | **→ doorbell** |
| `RAM_ACCEPTANCE_*.md`, `REBOOT_CHECKPOINT_*.md`, `RAM_MEDIA_TEST.md` | **→ doorbell** (history) |
| `doorbell_ram.py`, `ram_ssh.py`, `ram_*_trial.sh`, `ram-admission-init.sh`, `build_ram_admission.py`, `test_ram_*.py` | **→ doorbell**, after porting the TFTP RAM-boot sequence into `tools/oet boot` **-> doorbell** |
| `framing/`, `motion/`, `capture-timing/` | **→ photobooth** |
| `camera-preview/`, `build_preview.py`, `test_preview.py`, `MEDIA.md`, `build_media.py`, `test_media.py`, `media-service/` | **keep as reference for oetd's camera tile**, then delete once oetd displays video ** delete ** |
| `audio-owner/`, `build_audio_guard.py`, `test_build_audio_guard.py`, `test_audio_capture.py`, `test_speaker_low_hold.py`, `patches/audio-guarded-mic.patch` | **?** speaker/mic bring-up knowledge (GPIO50): move the facts into `docs/spec/peripherals/speaker.md`, then **→ doorbell** |
| `video_boomerang*.c`, `boomerang_*.h`, `test_video_boomerang*`, `venc_cpu_*`, `test_venc_cpu_trial.c` | **→ photobooth** |
| `__pycache__/` | **delete** (already ignored) |

## br-ext-oet213h/

| Path | Proposal |
| --- | --- |
| `configs/`, `package/`, `Config.in`, `external.*`, `README.md` | **keep** |
| `kernel/*-lock.json` (9 files) | **delete** (lock ceremony) **?** check `configure_platform.py` does not read them |
| `kernel/hi3516dv300-*`, `kernel/qemu-diagnostic_defconfig`, `kernel/oet-diagnostic_defconfig`, `kernel/oet-lab_defconfig`, `oet_panel_color_test*.c`, `oet_ram_framebuffer.c` | **→ `br-ext-oet213h/attic/`** (DV300-era bring-up; README already calls it historical) |
| `board/uniview/oet213h/*.dts` (13 variants) | **keep only the DTS the platform build uses**, the rest → `attic/` |
| `board/uniview/oet213h/openipc-ram/*-v1.patch`, `*-v5.patch`, `paging-trace.patch` | **?** keep only the patches `configure_platform.py` applies |
| `imported/` | **keep** (sources) |

## Commits on this branch

`495388ba oet213h: add uniview hi3516dv300 board support (wip staging)`: the subject says DV300.
**?** reword it when squashing.
