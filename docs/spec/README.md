# OET-213H hardware specification

The source of truth for app developers and the oetd MCP server. Rules for editing it:
`.claude/skills/oet-spec/SKILL.md`. Peripheral status: [INDEX.md](INDEX.md).

## Device

| Item | Value | Source |
| --- | --- | --- |
| Vendor / board | Uniview OET-213H | br-ext-oet213h/README.md |
| SoC | HiSilicon Hi3516CV500, ARM Cortex-A7, NEON/VFPv4 | br-ext-oet213h/README.md (hardware-verified); defconfig |
| SoC naming caveat | U-Boot and old artifacts say "hi3516dv300"; this is historical | br-ext-oet213h/README.md |
| RAM | — | — |
| Storage | eMMC, size — | dts (`attic/board/uniview/oet213h/oet213h-mmc-*.dts`); size — |
| Kernel | Linux 4.9.37 (OpenHisilicon tree), uImage load address 0x80008000 | contrib/oet213h/README.md; defconfig |
| Userland ABI | ARMv7 EABI, glibc, soft-float calling convention | contrib/oet213h/README.md |
| Toolchain | `arm-openipc-linux-gnueabi-` GCC 13, kernel headers 4.9 | defconfig |
| Power | — | — |

## Boot chain

| Stage | Detail | Source |
| --- | --- | --- |
| Bootloader | vendor U-Boot, prompt `uboot # ` | measured (screenlog.0) |
| Development boot | `tools/oet boot <file>` = `tftpboot 82000000 <host>:<file>; bootm 82000000` (RAM only, no flash write). U-Boot env: `ipaddr=192.168.0.4`, `ethaddr=48:ea:63:xx:xx:bb` (measured) | ../oet213h-doorbell/from-openipc/contrib/oet213h/doorbell_ram.py |
| RAM console | init from `build_ram_admission.py` prints `OET_OS_RAM_ADMISSION_ONLY`; the older photobooth-built image printed `OET_OPENIPC_RAM_CONSOLE_READY`. Then a shell on the serial console | contrib/oet213h/ram-admission-init.sh; br-ext-oet213h/attic/board/uniview/oet213h/openipc-ram/post_build.py |
| Kernel command line (built in) | `console=ttyAMA0,115200 earlycon=pl011,0x120a0000 keep_bootcon rdinit=/init init=/init root=/dev/ram0 blkdevparts=mmcblk0:-@759693312(oet-data) mmz=anonymous,0,0x90000000,0x4000000` | measured (`/proc/cmdline`, oet213h-ram-cleanup) |
| Persistent boot | — (stock firmware is still on eMMC) | — |

## Flash / eMMC layout

— (to be read from `cat /proc/partitions` and the U-Boot `bootargs`; **read-only**)

## Debug interfaces

| Interface | Detail | Source |
| --- | --- | --- |
| UART console | host `/dev/ttyUSB0`, 115200 8N1 | measured |
| Network | Ethernet; RAM-boot IP 192.168.0.5, stock firmware 192.168.0.2 | ../oet213h-doorbell/from-openipc/contrib/oet213h/doorbell_ram.py |

## oetd API

The local socket `/run/oetd.sock` carries JSON lines. Commands: `describe`, `get <id>`,
`set <id> <value>`, `subscribe`. Peripheral ids are the `oetd id` column of INDEX.md.
*Not implemented yet.*
