# Flash layout and sysupgrade

Layer L1. Status: **implemented, installed and verified on the board** (eMMC boot, settings, update from the eMMC system), 2026-10-27.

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

**Write fence.** The patched `himci` driver (`kernel.patch`) accepts only single-block CMD17/CMD24 and
EXT_CSD reads, and CMD24 only inside an allowed window:
- `kernel` (sectors 34816–67583, while `oet_kernel_ota`);
- `rootfs` plus `rootfs_data` (238592–893951);
- data (1483776 to the end).

Anything else is refused with `-EINVAL`, and a sticky `oet_fault` then fails every later eMMC request,
reads included, until reboot: `mmcblk0: error -22 sending status command`, `lost async page write`.
U-Boot, its env, `kernel_bak` … `update` and the rest of the old `cache` stay outside the window.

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
3. OpenIPC's `/init` unmounts `/proc` before it hands over. busybox init runs `/etc/inittab`:
   - `oet-start` mounts `/proc` again, then tmpfs `/run`, network, media, oetd;
   - then a console shell, started through `cttyhack` without `setsid`. busybox init already makes each
     child a session leader, so a `setsid` there forks and exits; init then respawns it without end, and
     the shells use up the memory in about an hour.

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
- The RAM image says `GITHUB_VERSION="<release>-ram"`, so sysupgrade never finds a rootfs image
  "Same version" as the RAM system and skips it. That happened on the first install.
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

### Install and updates (2026-10-27)

1. **First install (image `1793087256`).** The rootfs was skipped: "Same version, nothing to update",
   because the RAM system had the same release. The kernel was written. Booting from the eMMC:
   `No filesystem could mount root, tried: squashfs` → panic. The RAM version is now `-ram`.
2. **Second install.** `flashcp` erased, wrote and verified 10,876 KB, but the data never reached the
   eMMC. The verify had read the kernel's cache.
   - A test write, approved by the user, gave `lost async page write`, `cache flush error -22` and
     `tried to reset card, got error -22`, then every read failed.
   - EXT_CSD showed no eMMC write protection (`USER_WP=0x00`, `BOOT_WP=0x00`; CSD PERM/TMP WP 0).
   - The cause was the himci write fence (§1), whose window did not cover `rootfs` or `rootfs_data`.
     The window was widened.
3. **Install of image `1793110505`, from a RAM boot:**
   ```text
   Kernel updated to 04:53:29 2026-09-16
   RootFS updated to a369ece58e250dbd140c
   VFS: Mounted root (squashfs filesystem) readonly on device 31:1.
   jffs2: ... Cowardly refusing to erase blocks on filesystem with no valid JFFS2 nodes
   mount: mounting /dev/mtdblock2 on /overlay failed: Input/output error
   Formatting flash...                          # OpenIPC /init, first boot: rootfs_data held old cache data
   OET_NET mac=48:ea:63:xx:xx:xx
   ```
   Two problems on this boot:
   - `/proc` was missing (`cat: can't open '/proc/sys/kernel/random/boot_id'`, storage `mounted:false`);
   - the console shell respawned without end (the `setsid`). After about an hour the board froze: it
     still answered ping, but SSH, the console and the screen did not respond.

   Both are fixed (§2).
4. **Image `1793119050`, installed from a RAM boot:** `RootFS updated to 506b016c23f944067d75`, then
   from the eMMC boot:
   ```text
   /dev/root on /rom type squashfs (ro,relatime)
   /dev/mtdblock2 on /overlay type jffs2 (rw,relatime)
   overlay on / type overlay (rw,relatime,lowerdir=/,upperdir=/overlay/root,workdir=/overlay/work)
   proc on /proc type proc (rw,nosuid,nodev,noexec,relatime)
   tmpfs on /run type tmpfs (rw,nosuid,nodev,relatime,mode=755)
   /dev/mmcblk0p4 on /run/data type ext4 (ro,relatime,data=ordered)
   OET_MEDIA ok · OETD ssh {"running":true} · editor running · OETD storage {"mounted":true,"size_bytes":3199729664,...}
   one /bin/sh; tools/oet run works on the console; Mem free 233 MB
   ```
   `/etc/oet-persist-test`, written on the earlier eMMC boot (`Tue Oct 27 15:27:45 UTC 2026`), was still
   there: the settings survive a reboot and a rootfs update.
5. **Update from the eMMC system** (`sysupgrade -z --force_ver …`, same image):
   ```text
   Moving the flash phase into RAM
   RAM left to flash from: 232440 KB
   Flashing from RAM (pid 3187)
   Kernel updated to 04:53:29 2026-09-16
   RootFS updated to 506b016c23f944067d75
   Unconditional reboot
   VFS: Mounted root (squashfs filesystem) readonly on device 31:1.
   OET_MEDIA ok · OETD ssh running · storage mounted
   ```
   The `/etc` marker was still there after it. (From a RAM boot, sysupgrade says "Could not move into RAM;
   flashing in place instead": the initramfs cannot pivot_root. That is harmless there, since the eMMC
   rootfs is not in use.)
6. **Update 2026-10-28** (review build: oetd abort handler + group kill, `panic=10`, lights DTS node dropped,
   stock `oet-emmc`/`oet-usb` removed), from the RAM boot of the same build, files fetched by TFTP into `/tmp`
   and checked: `uImage.hi3516cv500` `bb739b6a…` (2,200,244 B), `rootfs.squashfs.hi3516cv500` `ea22b247…`
   (8,585,216 B). `sysupgrade -z --kernel=… --rootfs=…`: the board rebooted while `tools/oet run` waited, so the
   script's own output was lost under the new system's `OETD` lines (read it with `tools/oet log` next time).
   After: `head -c 2200244 /dev/mtdblock0` and `head -c 8585216 /dev/mtdblock1` hash exactly as the two files;
   `/proc/mounts` has `/dev/mtdblock2 /overlay jffs2` and `overlay /`; `GITHUB_VERSION="9634c105185542174dfc"`
   (no `-ram`); `panic=10` in `/proc/cmdline`; `/usr/sbin/oet-start` has the `[ $? -eq 134 ]` loop; oetd is its own
   process group leader; `describe` answers; :80 and :22 listen. oet-data stayed `ro` at `/run/data`.
7. **Update 2026-10-28, from the eMMC system** (build of 29d2ba1b: `/usr/bin/nc` linked to oetd), files pushed
   over SSH into `/tmp` and checked (`uImage.hi3516cv500` `bb739b6a…` unchanged, `rootfs.squashfs.hi3516cv500`
   `7fc6ecee…`, 8,585,216 B), `sysupgrade -z … >/dev/console 2>&1 &` with `tools/oet log` capturing:
   ```text
   Moving the flash phase into RAM
   RAM left to flash from: 233676 KB
   Flashing from RAM (pid 8293)
   Kernel
   Same version, nothing to update
   RootFS
   RootFS updated to 8024001712a09cbd38a5
   Unconditional reboot
   reboot: Restarting system
   ```
   After the reboot: `overlay /` on `/dev/mtdblock2`, `head -c 8585216 /dev/mtdblock1` hashes `7fc6ecee…`,
   `/usr/sbin/oet-start` links `/usr/bin/nc`, `describe` answers, `panic=10` in the command line.
