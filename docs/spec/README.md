# OET-213H hardware specification

The source of truth for app developers and the oetd MCP server. Rules for editing it:
`.claude/skills/oet-spec/SKILL.md`. Peripheral status: [INDEX.md](INDEX.md).

## Device

| Item | Value | Source |
| --- | --- | --- |
| Vendor / board | Uniview OET-213H | br-ext-oet213h/README.md |
| SoC | HiSilicon Hi3516CV500, ARM Cortex-A7, NEON/VFPv4 | br-ext-oet213h/README.md (hardware-verified); defconfig |
| SoC naming caveat | U-Boot and old artifacts say "hi3516dv300"; this is historical | br-ext-oet213h/README.md |
| RAM | 320 MiB to Linux (stock `mem=320M`); MemTotal 316800 kB under this kernel; MMZ 64 MiB at 0x90000000 | measured (evidence E#soc); stock bootargs E#emmc |
| Storage | eMMC "004GA0", 3.69 GiB + 2×2 MiB boot areas; SD slot on HIMCI 0x100f0000 | measured (evidence E#emmc) |
| Display | 7" 600×1024 MIPI DSI; panel vendor varies per unit (HOLITECH, YIQING, QIUTIANWEI, RUIFUHUA profiles) | vendor-firmware (stock init.sh, evidence E#display) |
| Datasheet (UV-OET-213H-BTS1) | [UV-OET-213H-BTS1.html](UV-OET-213H-BTS1.html): "Caméra à double capteur pour reconnaissance faciale", sensor "Double objectif avec IR et WDR"; MF 13.56 MHz card reader; wrist thermopile (30–45 °C, ±0.3 °C, 1–2.5 cm); 7" 600×1024 touch LCD; TCP/IP, USB, RS485, Wiegand IN/OUT; door sensor, push button, doorbell, relay; 1 alarm out, 2 alarm in; DC 12 V / 2 A; IP54 | vendor datasheet |
| Product profile | `QPTSV2R2B09` (stock GPIO table `gstGpioQPTSV2R2B09`); stock firmware QPTS-B2209.3.19 | vendor-firmware (evidence E#gpio-table) |
| Kernel | Linux 4.9.37 (OpenHisilicon tree), uImage load address 0x80008000 | contrib/oet213h/README.md; defconfig |
| Userland ABI | ARMv7 EABI, glibc, soft-float calling convention | contrib/oet213h/README.md |
| Toolchain | `arm-openipc-linux-gnueabi-` GCC 13, kernel headers 4.9 | defconfig |
| Power | — | — |

## Boot chain

| Stage | Detail | Source |
| --- | --- | --- |
| Bootloader | vendor U-Boot, prompt `uboot # ` | measured (screenlog.0) |
| Development boot | `tools/oet boot <file>` = `tftpboot 82000000 <host>:<file>; bootm 82000000` (RAM only, no flash write). U-Boot env: `ipaddr=192.168.0.4`, `ethaddr=48:ea:63:xx:xx:bb` (measured) | ../oet213h-doorbell/from-openipc/contrib/oet213h/doorbell_ram.py |
| RAM console | init from `build_ram_admission.py` prints `OET_OS_RAM_ADMISSION_ONLY`; the older photobooth-built image printed `OET_OPENIPC_RAM_CONSOLE_READY`. Then a shell on the serial console | contrib/oet213h/ram-admission-init.sh |
| Kernel command line (DTB `bootargs`) | console, `rdinit=/init init=/init root=/dev/mtdblock1 rootfstype=squashfs`, blkdevparts and block2mtd for the flash layout, `mmz=anonymous,0,0x90000000,0x4000000`, `panic=10` (2026-10-28: a board halted in a panic stalls the LAN switch it is on, user-confirmed; it reboots instead): full text in [oetd-flash.md](oetd-flash.md) | `ram-boot.dtsi` |
| Persistent boot | eMMC `kernel` + squashfs `rootfs` + jffs2 `rootfs_data`, installed with OpenIPC `sysupgrade` ([oetd-flash.md](oetd-flash.md)) | — |

## Flash / eMMC layout

Stock layout, from `bootargs` in the U-Boot env (evidence E#emmc). Offsets are in MiB from the start of `mmcblk0`:

| Offset | Size | Name | Content today |
| ---: | ---: | --- | --- |
| 0 | 1 | boot | U-Boot; its env is at 0x80000 (CRC + `key=value\0`) |
| 1 | 16 | bootlogo | |
| 17 | 16 | kernel | stock uImage "Linux-4.9.37", 11,408,520 B (read 2026-10-26); the flash layout's `kernel` ([oetd-flash.md](oetd-flash.md)) |
| 33 | 16 | kernel_bak | stock uImage "Linux-4.9.37", 2020-04-23, sha256 `a20d2670…` |
| 49 | 16+16 | config, config_bak | |
| 81 | 1+1+1 | cliinfo, cliinfo_bak, mtd_runtime | |
| 84 | 32 | calibration | |
| 116 | 0.5 | update | |
| 116.5 | 304 | program | stock ext4 userland, sha256 `a3bab1ca…`; the flash layout's `rootfs` |
| 420.5 | 304 | cache | its first 16 MiB: the flash layout's `rootfs_data` |
| 724.5 | rest | data | used here as `oet-data` (`blkdevparts=mmcblk0:-@759693312`) |

Stock U-Boot boots `mmc read 0 82000000 8800 8000`, i.e. the `kernel` partition. An earlier OpenIPC image
written there (photobooth repo) is gone: on 2026-10-26 it held the stock kernel again.

## Debug interfaces

| Interface | Detail | Source |
| --- | --- | --- |
| UART console | host `/dev/ttyUSB0`, 115200 8N1 | measured |
| Network | Ethernet; RAM-boot IP 192.168.0.5, stock firmware 192.168.0.2 | ../oet213h-doorbell/from-openipc/contrib/oet213h/doorbell_ram.py |

## oetd API

The local socket `/run/oetd.sock` carries JSON lines. Commands: `describe`, `get <id>`,
`set <id> <value>`, `subscribe`. Peripheral ids are the `oetd id` column of INDEX.md. Custom screen layouts and the web editor (implemented 2026-10-26): [oetd-ui.md](oetd-ui.md).
Binary streams (`stream pcm …`, `stream h264`) and service binaries (`service …`): [oetd-services.md](oetd-services.md).
- [oetd-apps.md](oetd-apps.md): installed apps (program, screen, web app), supervised by oetd.
- [oetd-flash.md](oetd-flash.md): the eMMC layout (block2mtd `kernel`/`rootfs`/`rootfs_data`) and OpenIPC `sysupgrade`.
- oetd lifecycle (`contrib/oet213h/oet-start.sh`, both boots): SIGTERM is the clean stop (exit 0, stays stopped).
  SIGABRT/SIGSEGV/SIGBUS (every Rust panic ends in SIGABRT, `panic = "abort"`) run `on_fatal` (main.rs): the camera is
  stopped under a 2 s bounded lock, then exit 134 = restart after 2 s, or 135 = lock busy, no restart. Restarting
  oetd without that teardown panics the kernel in the VI interrupt (`gdc_get_node_from_free_list`, measured
  2026-10-28). Evidence 2026-10-28, RAM image, camera streaming, `kill -6 $(pidof oetd)`: console
  `OETD abort: camera stopped`, 2 s later `OETD data already mounted at /run/data` … `OETD ready`, new pid 915
  (was 770), `describe` answers, uptime continuous. The abort also SIGTERMs oetd's process group (oetd is its
  own group leader, `setpgid(0, 0)`) and the active app's group, so the restart can bind :80/:8080 again:
  measured 2026-10-28, old `httpd` 785 gone, new `httpd` 838 child of the new oetd 833 on :80. `dropbear`
  daemonises into its own session and survives; the old instance keeps serving :22 (harmless; `-F` would
  keep it in the group, not done yet).
- [oetd-mcp.md](oetd-mcp.md): the MCP server (`oetd mcp`, :8080/mcp, bearer token), every tool one socket request.
