# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

This is the OpenIPC fork for **one device, the OET-213H**. It does two things: hardware
enablement on OpenIPC/Buildroot, and **oetd**, a small Rust daemon that shows the device's own
state on its screen. It contains no application. Photobooth, doorbell or anything else lives in
another repository and talks to the hardware only through oetd.

`AGENTS.md` is a symlink to this file. The upstream OpenIPC contributor rules are in
`docs/upstream-CLAUDE.md`. They apply **only** when preparing a pull request to OpenIPC/firmware.

## Port status: done (2026-10-25)

The OpenIPC port of the OET-213H is complete. The 15 `enabled` peripherals in `docs/spec/INDEX.md` are
in the RAM image, and oetd serves each one on screen and on `/run/oetd.sock`. The evidence is in
`docs/spec/evidence/2026-10-25-oetd.md`. Every other row is out of scope unless the user reopens it.
Those rows are the terminal-block I/O, tamper, the second camera, BLE, Wi-Fi, IR, RS-485, Wiegand, the
watchdog and the SD slot. Their known facts stay in `docs/spec/OPEN_QUESTIONS.md`.
New work here is maintenance, or a generic L2 API requested by an app.

## oetd platform status: UI v1 done (2026-10-26, tag `oetd-ui-v1`)

- Screen layouts: `ui.conf` on oet-data (`docs/spec/oetd-ui.md`), loaded at boot with a fallback to
  `.prev`, then to the built-in layout. Layouts are managed over the socket (`ui …`).
- Web editor on BusyBox httpd (§5): off until `editor password` is set on the console. The preview is
  rendered by oetd itself (`ui render`).
- Device settings in `oet-data/oetd/` (`docs/spec/oetd-settings.md`). SSH is off by default, public
  keys only.
- oet-data: the journal was replayed once with the user's OK (stock data no longer needed). oetd
  writes only `oetd/`, through `data::with_rw`.
- UI gaps for apps (events, pages, variables, …) and future services (go2rtc, MCP):
  `docs/spec/ui/INDEX.md`.
- Services (2026-10-26, issues #1–#3): service binaries on oet-data (`service …`), raw PCM and
  H.264 on the socket (`stream pcm|h264`, client `oetd stream`); go2rtc verified. `docs/spec/oetd-services.md`.
- Apps (2026-10-26): installed on oet-data, supervised, own the screen, web app at `/apps/<name>/`
  (`app …`, `docs/spec/oetd-apps.md`).
- Flash layout (2026-10-27): the eMMC regions are MTD `kernel`/`rootfs`/`rootfs_data` (block2mtd), installed
  and updated with OpenIPC's unchanged `sysupgrade -z --kernel=… --rootfs=…` (`docs/spec/oetd-flash.md`).
  The build also emits `uImage.hi3516cv500` and `rootfs.squashfs.hi3516cv500`; the RAM image stays the dev boot.
  oet-data is `mmcblk0p4` now. sysupgrade, flashcp and flash_eraseall are flash writes: ask each time.
  The device boots the platform from the eMMC (installed 2026-10-27). himci only writes inside its fence
  (kernel, rootfs, rootfs_data, data); a write outside it wedges all eMMC I/O until reboot.
- MCP server (2026-10-26): `oetd mcp` on `:8080/mcp`, off until `mcp token` on the console; every tool is one
  socket request (`docs/spec/oetd-mcp.md`). It embeds `oetd-ui.md` and `oetd-apps.md`, so those two specs
  are pinned build inputs: refresh their sha256 in the lock when you edit them.

## Device facts (verified on hardware: do not re-verify unless something contradicts them)

- SoC **Hi3516CV500**, Cortex-A7, Linux 4.9.37, glibc, EABI with the soft-float calling convention.
  U-Boot strings, file names and imported artifacts that say `hi3516dv300` are historical.
  Never "fix" the board towards DV300.
- Panel: 7" 600×1024 portrait **MIPI DSI** (not LVDS; U-Boot brings it up). Framebuffer `/dev/fb1`, ARGB1555. Touch: GT911. Camera: SC2310.
- Serial console: `/dev/ttyUSB0`, 115200 8N1. The U-Boot prompt is `uboot # `. The Linux RAM
  console prints `OET_OS_RAM_ADMISSION_ONLY` (older images: `OET_OPENIPC_RAM_CONSOLE_READY`), then
  shows a `~ # ` or `/ # ` prompt.
- Boot during development is RAM-only: U-Boot runs `tftpboot 82000000 <host>:<file>` and then
  `bootm 82000000`. The host TFTP root is `/var/lib/tftpboot`. Nothing is written to eMMC.
- Everything else is in `docs/spec/`. `docs/spec/INDEX.md` lists every peripheral with its status.

## Three layers: name the one you touch before editing

| Layer | Owns | Directory |
| --- | --- | --- |
| L1 OS | defconfig, kernel config, DTS, drivers, module loading, overlay | `br-ext-oet213h/`, `tools/firmware/` |
| L2 Platform | oetd (Rust daemon, `/run/oetd.sock` API, screen UI), hardware spec | `oetd/`, `docs/spec/` |
| L3 Apps | **not here** | sibling repos (`../oet213h-photobooth`, `../oet213h-doorbell`) |

An application need is never implemented here. Write it as a request for a generic L2 API in
`docs/spec/OPEN_QUESTIONS.md`. L3 code that used to live here is in each app repo under
`from-openipc/`. Exception (user, 2026-10-26): generic **client** services that any app can use,
such as a SIP user agent or a Home Assistant API client, are L2 and live here. The device never runs a
SIP or HA server: it calls them at their IP and API.

## Definition of done: one peripheral (L1)

1. Its driver or module is in the image built from `br-ext-oet213h/`.
2. `docs/spec/peripherals/<name>.md` is filled in from `_TEMPLATE.md`, including its oetd contract
   (`get`/`set` and the screen tile).
3. One smoke-test command runs on the device through `tools/oet run`, **after a fresh boot**, and its
   **actual output** is pasted into the spec.

`INDEX.md` says `enabled` once all three are true. `enabled` means ready to be implemented in oetd;
the oetd work itself is L2, phase 4. A successful build or a passing host test proves nothing about the
hardware; only the device does.

## Anti-loop rules

- **At most 3 attempts per hypothesis.** After the third failure, stop. Write the symptom, what you
  tried and the raw output to `docs/spec/OPEN_QUESTIONS.md`, set the status to `blocked`, then move
  to the next peripheral or ask the user.
- Work on one peripheral at a time. Do not refactor in the middle of a bring-up.
- No lock files, SHA receipts, `*-first/second/third` output directories or acceptance reports
  unless the user asks for one. The evidence is the command output pasted into the spec, nothing more.
- Use `tools/oet` for device access. Do not write a new serial or SSH script for a task. If
  `tools/oet` lacks something, extend it and its test.
- **A missing platform element** (a library, a driver, an API an app or service needs, e.g. ALSA)
  gets a GitHub issue on `bdherouville/oet213h-openipc`:
  `gh issue create --label missing-element` with the template
  `.github/ISSUE_TEMPLATE/7-missing-element.yml`, including board evidence. Link the issue from the
  spec, and keep a one-line pointer in `OPEN_QUESTIONS.md`.

## Device access and safety

```sh
tools/oet run "dmesg | tail -20"      # Linux console only; exits with the command's rc
tools/oet run -t 60 "<slow cmd>"      # timeout in seconds (default 15)
tools/oet log -t 30                   # listen to the console without sending anything (boot)
tools/oet push build/x /tmp/x         # over SSH (cat > dest), works with busybox
tools/oet reboot
tools/oet boot oet213h-ram-x.uImage   # RAM boot: reboot -> Ctrl-C at autoboot -> tftpboot -> bootm (file must be in /var/lib/tftpboot)
tools/oet boot --wait 600 x.uImage     # same, when there is no shell (a panic): waits for a manual power cycle
python3 tools/test_oet.py             # the tool's self-test against a fake pty
```

The settings come from the environment: `OET_SERIAL`, `OET_BAUD`, `OET_HOST_OPENIPC` (SSH)
and `OET_SSH_USER`. `CLAUDE.local.md` holds the local values.

- **Never write flash.** That covers `sf erase/write/update`, `mmc write/erase`, `sysupgrade`,
  `fw_setenv`, `saveenv`, `flash_erase`, `flashcp`, `nandwrite` and `dd of=/dev/mmcblk*|mtd*`.
  `tools/oet` refuses all of them unless given `--allow-flash`, and a PreToolUse hook
  (`.claude/hooks/flash_guard.py`) asks the user before any Bash command that contains one.
  Ask in the current turn, every time.
- At U-Boot, a bare Enter **repeats the last command**. `tools/oet run` refuses to act at the
  U-Boot prompt. `tools/oet boot` is the only sanctioned U-Boot path: it sends just
  `setenv ipaddr $OET_HOST_UBOOT` (RAM only, never `saveenv`; the stock env says 192.168.0.2, the stock
  firmware's IP), `printenv`, `tftpboot` and `bootm`. Anything else at U-Boot, ask the user. Staging a file in
  the TFTP root needs `sudo install -m 0644 <uImage> /var/lib/tftpboot/<name>`.

## Build

```sh
make BOARD=oet213h_s543_platform     # kernel + modules, then the RAM-bootable uImage, into build/oet213h-<timestamp>-{platform,ram}
```

The recipe is in the top-level `GNUmakefile` (read before `Makefile`, which stays byte-for-byte
upstream); it hands off to the offline Python tools in `contrib/oet213h/` (see its
`README.md`). It never goes through the upstream defconfig path:
`br-ext-oet213h/configs/oet213h_s543_platform_defconfig.in` is a template that `configure_platform.py`
fills in from the offline cache in `build/oet213h-platform-cache`. Downloads are disabled. To run the
steps by hand (the tools refuse relative paths):

```sh
python3 contrib/oet213h/configure_platform.py --output $PWD/build/oet213h-platform-<name> --execute --build --jobs 6 --cargo $(rustc --print sysroot)/bin/cargo
python3 contrib/oet213h/build_ram_admission.py --platform $PWD/build/oet213h-platform-<name> \
  --reference-rootfs $PWD/build/oet213h-reference-rootfs.cpio --output $PWD/build/oet213h-ram-<name> --execute
```

The platform step builds a kernel and modules only (`BR2_INIT_NONE`, no rootfs). The RAM step
links that kernel with the reference rootfs, replacing only init (`contrib/oet213h/ram-admission-init.sh`).

Every input file is hash-pinned in `locks/oet213h-platform.json`, and `configure_platform.py`
refuses to run if one changes. That lock is the build manifest, not ceremony: an edit to an L1
input means updating its sha256 there in the same change. The oetd sources, the
`tools/oet-probe/csrc` shims it compiles and `docs/spec/INDEX.md` are pinned too
(`OETD_INPUTS` in `configure_platform.py`). Any oetd edit, and any edit to INDEX.md, needs its
sha256 updated in the same commit, and a new oetd source file needs adding to `OETD_INPUTS`
(`test_platform` fails otherwise). Tests:
`cd contrib/oet213h && python3 -m unittest test_platform test_sdk test_ram_admission`.

### tools/oet-probe (L1 smoke tests: fb, tone, mic)

The MPP audio calls live in `csrc/mpp_shim.c`, built against the CV500 SDK headers. Linking needs a copy of the
board's `/opt/oet-camera`, which can be extracted from `build/oet213h-reference-rootfs.cpio`:

```sh
SDK=$PWD/output-oet213h-sdk-first/bin/arm-openipc-linux-gnueabi-gcc
CC_armv7_unknown_linux_gnueabi=$SDK CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_LINKER=$SDK \
OET_SDK_INCLUDE=$(ls -dt $PWD/build/oet213h-*-platform/output/build/oet-s543-media-*/kernel/include/hi3516cv500 | head -1) \
OET_MPP_LIBS=/path/to/extracted/opt/oet-camera \
cargo build --release --target armv7-unknown-linux-gnueabi --manifest-path tools/oet-probe/Cargo.toml
sudo install -m 0644 tools/oet-probe/target/armv7-unknown-linux-gnueabi/release/oet-probe /var/lib/tftpboot/
tools/oet fetch oet-probe /run/oet-probe      # /tmp is noexec on the board
```

### oetd (Rust)

The Rust target is `armv7-unknown-linux-gnueabi` (glibc, soft-float ABI), already installed through
rustup. `make BOARD=oet213h_s543_platform` builds it as the `oetd` Buildroot package
(`br-ext-oet213h/package/oetd/`, host toolchain via `--cargo`) and the RAM image starts it after
`OET_MEDIA`; it prints `OETD ready` on the console. By hand, with the same env as oet-probe:

```sh
SDK=$PWD/output-oet213h-sdk-first/bin/arm-openipc-linux-gnueabi-gcc
CC_armv7_unknown_linux_gnueabi=$SDK CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABI_LINKER=$SDK \
OET_SDK_INCLUDE=$(ls -dt $PWD/build/oet213h-*-platform/output/build/oet-s543-media-*/kernel/include/hi3516cv500 | head -1) \
OET_MPP_LIBS=/path/to/extracted/opt/oet-camera OETD_SPEC=$PWD/docs/spec/INDEX.md \
cargo build --offline --release --target armv7-unknown-linux-gnueabi --manifest-path oetd/Cargo.toml
cargo test --manifest-path oetd/Cargo.toml          # host tests
```

On the board, `echo describe | nc -U /run/oetd.sock` (or `oetd ctl`) is the socket client: BusyBox `nc` has
no `-U`, so init links `/bin/nc` and `/usr/bin/nc` to oetd, which serves `-U` and hands any other `nc` use to BusyBox
(`oetd ctl` is the same client under any PATH).

Keep the dependency list short; every crate costs flash. The video path goes through the vendor MPP
C libraries (`oetd/csrc/video.c`): there is no VO module in the image, so VPSS → TDE writes the camera
band into `/dev/fb1` through an MMZ buffer, and oetd draws its tiles around it on the same surface.

## Agent delegation

| Agent | Model | Use for |
| --- | --- | --- |
| `device-runner` | haiku | running commands on the device, reading long logs; returns raw output plus a summary |
| `oetd-dev` | sonnet | Rust daemon and UI |
| `spec-writer` | sonnet | turning evidence into `docs/spec/` entries |
| `bringup-engineer` | opus | kernel config, DTS, drivers, vendor SDK loading |

Escalation: sonnet-level work goes to `bringup-engineer` after 2 failed attempts, or immediately
for anything in kernel space. Send long dmesg or log reading to `device-runner` rather than into
the main context.

## Skills

- `oet-device`: talking to the board through `tools/oet`, and recovering a stuck console.
- `oet-bringup`: the per-peripheral checklist and inventory techniques.
- `oet-spec`: the spec template, and the rule that every fact names its source.

## Engineering, Architecture & Mandatory Test Policy

- **Tests ship with every change**: every new feature, UI change, sensor/peripheral, API command, or bugfix MUST ship with unit tests AND touchscreen/scenario tests in the same commit/PR.
- **100% Sensor/Peripheral Contract Gate (L2 `oetd`)**: every enabled peripheral in `docs/spec/INDEX.md` plus `wifi`, `update`, and `system` MUST have unit + contract dispatch tests, and every UI change MUST pass layout-switch and active-flash regression tests.
- **Quality & Safety Gates**:
  - `cargo clippy --locked --manifest-path oetd/Cargo.toml --all-targets -- -D warnings` and `cargo test --locked --manifest-path oetd/Cargo.toml` (plus `make test` / `make test-all` from the workspace root) MUST pass.
  - Zero secrets, tokens, or credentials in Git.
  - Strict L1/L2/L3 layer separation (never put app-specific logic in `oet213h-openipc/`).
  - Never write flash or push to GitHub / publish releases without explicit user authorization.

## Commit style

`area: lowercase imperative summary`, for example `oetd: show rfid tag id` or
`oet213h: enable gt911 touch`. No AI-assistant footers.
