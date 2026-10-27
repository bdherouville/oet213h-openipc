# Flash layout and sysupgrade

Layer L1. Status: **implemented, RAM boot verified; first eMMC install pending the user's OK**, 2026-10-27.

The platform installs on the eMMC with OpenIPC's own tools, unchanged: `sysupgrade` (from
`general/overlay/usr/sbin/sysupgrade`) and OpenIPC's `/init` (`general/overlay/init`). Both only know
MTD flash, so the kernel shows the eMMC regions they need as **named MTD devices** through
`block2mtd`. Nothing is repartitioned on the disk; U-Boot, its env and `bootcmd` are never written.

## 1. Layout

Kernel command line, from the DTB `bootargs`
(`br-ext-oet213h/imported/board/uniview/oet213h/reproducible/ram-boot.dtsi`):

```
rdinit=/init init=/init root=/dev/mtdblock1 rootfstype=squashfs
blkdevparts=mmcblk0:16M@17825792(kernel),304M@122159104(rootfs),16M@440926208(rootfs_data),-@759693312(oet-data)
block2mtd.block2mtd=/dev/mmcblk0p1,64KiB,kernel block2mtd.block2mtd=/dev/mmcblk0p2,64KiB,rootfs
block2mtd.block2mtd=/dev/mmcblk0p3,64KiB,rootfs_data
```

| MTD | Block | Offset | Size | Content |
| --- | --- | --- | --- | --- |
| mtd0 `kernel` | mmcblk0p1 | 17 MiB (sector 0x8800) | 16 MiB | uImage; stock U-Boot `bootcmd=mmc read 0 82000000 8800 8000;bootm` loads it |
| mtd1 `rootfs` | mmcblk0p2 | 116.5 MiB (stock `program`) | 304 MiB | squashfs xz, `root=/dev/mtdblock1` |
| mtd2 `rootfs_data` | mmcblk0p3 | 420.5 MiB (start of stock `cache`) | 16 MiB | jffs2 overlay: settings under /etc |
| — | mmcblk0p4 `oet-data` | 724.5 MiB | rest | ext4, oetd's data (apps, services, layouts), as before |

The details of the 4.9 kernel:
- `CONFIG_MTD_BLOCK2MTD=y`, set by `kernel_config()` in `configure_platform.py`.
- A patch in `kernel.patch` adds an optional `,<label>` that names the MTD, and keeps up to 4
  boot-time parameters (the stock driver keeps only the last one).
- When built in, the parameter is `block2mtd.block2mtd=`.
- The erase size is written `64KiB`; the 4.9 parser refuses `64K`.

`block2mtd` holds p1–p3 exclusively: use `/dev/mtdN` and `/dev/mtdblockN`, not the mmcblk partitions.
oetd finds oet-data by `PARTNAME=oet-data`.

## 2. Images

`make BOARD=oet213h_s543_platform` writes three files to `build/oet213h-<ts>-ram/images/`:

| File | What |
| --- | --- |
| `uImage` | the RAM image for `tools/oet boot`: kernel plus initramfs, `/init` = `ram-admission-init.sh` |
| `uImage.hi3516cv500` | the eMMC kernel: the same kernel and DTB without initramfs, named `Linux-4.9.37-hi3516cv500`; the header time follows the payload, so sysupgrade skips an unchanged kernel |
| `rootfs.squashfs.hi3516cv500` | the same rootfs as the initramfs, as squashfs xz; only `/init` differs (OpenIPC's) |

Both rootfs variants carry:
- `/usr/sbin/sysupgrade`;
- `/usr/sbin/oet-start`, the platform start shared by both boots;
- `/etc/inittab`, used by the eMMC boot;
- `/etc/hostname` = `openipc-hi3516cv500`;
- `/etc/os-release` with `BUILD_PLATFORM=hi3516cv500_platform_oet213h` and `GITHUB_VERSION=<release>`;
- the `/overlay` and `/rom` mount points.

The same kernel and DTB serve both boots: with an initramfs, `rdinit=/init` runs it; without one, the
kernel mounts `root=`.

eMMC boot sequence:
1. U-Boot loads `kernel`.
2. The squashfs is mounted, and OpenIPC's `/init` puts the jffs2 `rootfs_data` overlay over it (it
   formats `rootfs_data` the first time) and pivots.
3. busybox init runs `/etc/inittab`: `oet-start` (tmpfs `/run`, network, media, oetd), then a console
   shell.

## 3. Install and update

First install, from a RAM boot of an image that has these files:

```sh
tools/oet push build/oet213h-<ts>-ram/images/uImage.hi3516cv500 /tmp/uImage.hi3516cv500
tools/oet push build/oet213h-<ts>-ram/images/rootfs.squashfs.hi3516cv500 /tmp/rootfs.squashfs.hi3516cv500
sysupgrade -z --kernel=/tmp/uImage.hi3516cv500 --rootfs=/tmp/rootfs.squashfs.hi3516cv500   # on the board
```

- `-z` stops this fork's script replacing itself with upstream's.
- `-n` also erases `rootfs_data`, clearing the /etc settings.
- Later updates run the same command on the eMMC-booted system. sysupgrade moves itself to RAM before
  it rewrites the live rootfs, then reboots.
- Every sysupgrade / flashcp / flash_eraseall is a flash write: the guard asks each time.

**Recovery:** Ctrl-C at autoboot and `tools/oet boot <RAM uImage>` (TFTP). U-Boot is never written.

## 4. Evidence

Host:
- contrib unittest (`test_platform` kernel delta; `test_ram_admission`: the changed members, the flash
  kernel name and time, a squashfs round trip with owners, a char device, a hard link and `/init`);
- `cargo test` (oetd).

The reference rootfs gives an 11.1 MB squashfs. `unsquashfs -lln` shows 528 entries 0/0, `var/www`
33/33, `dev/console` `c 5,1`, and `/tmp` 1777.

Board, RAM image `oet213h-1793087256-ram` (14,086,312 B), fresh boot, read-only:

```text
mtd0: 01000000 00010000 "kernel"
mtd1: 13000000 00010000 "rootfs"
mtd2: 01000000 00010000 "rootfs_data"
block2mtd: mtd0: [kernel] erase_size = 64KiB [65536]        (likewise rootfs, rootfs_data)
mmcblk0: p1(kernel) p2(rootfs) p3(rootfs_data) p4(oet-data)
tmpfs /run tmpfs rw,nosuid,nodev,relatime,mode=755 0 0
/dev/mmcblk0p4 /run/data ext4 ro,relatime,data=ordered 0 0
openipc-hi3516cv500 · BUILD_PLATFORM=hi3516cv500_platform_oet213h · /usr/sbin/sysupgrade 168035 B
OETD storage {"mounted":true,"size_bytes":3199729664,"oetd_dir":true,"writable":true,"reason":null}
```

Files staged in `/tmp` match the host: `uImage.hi3516cv500` `5644beb9…` (2,201,040 B),
`rootfs.squashfs.hi3516cv500` `6e649e06…` (11,137,024 B).
