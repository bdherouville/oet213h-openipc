# USB host (`usb`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Controller | xHCI at 0x100e0000, irq 29; root hubs `1d6b:0002` (USB 2) and `1d6b:0003` (USB 3) | measured E#usb |
| Hub | Cypress `04b4:6570`, 4 ports, on bus 1 port 1 | measured |
| Port used in the test | `1-1.3` (hub port 3), high-speed | measured (below) |
| Power | `usb hub power` GPIO87, stock `OUT_HIGH`. Our image does not drive it, yet the hub enumerates | vendor-firmware E#gpio-table; stock `catgpiodev` 2026-10-25; measured |
| Physical ports | **one** port reachable from outside; the stick on it enumerated as `1-1.3` (hub port 3). The other 3 hub ports are internal or unused (inferred; stock `init.sh` expects an optional USB Wi-Fi dongle) | user 2026-10-25 "1 port accessible uniquement"; measured |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | xhci-hcd, usb-storage and usbhid built in. `fat.ko` and `vfat.ko` are modules (`CONFIG_VFAT_FS=m`) in `/lib/modules/`, loaded at boot by `contrib/oet213h/oet-start.sh:31`; NLS cp437/iso8859-1/utf8 built in |
| DTS node | in-tree `hi3516cv500-demb.dts` xHCI node |
| Device node | `/dev/sdX`, `/dev/sdXN`; a stick shows up as `sd 0:0:0:0` |
| Loaded by | the kernel at boot; `fat.ko` and `vfat.ko` by `contrib/oet213h/oet-start.sh:31` |

## Smoke test

```sh
# with a FAT32 stick plugged in
tools/oet run -t 40 "lsusb; dmesg | grep -E 'usb 1-|sd 0:0:0:0'; mkdir -p /run/usb; mount -t vfat -o ro /dev/sda1 /run/usb && df -h /run/usb && umount /run/usb"
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, fresh RAM boot of `oet213h-ram-media.uImage` (boot_id `a6a8456d-4f88-4752-ba01-297895abe82c`), a 32 GB Transcend
stick plugged in by the user. The file listing of the stick is left out (user content).

```text
Bus 001 Device 001: ID 1d6b:0002
Bus 001 Device 003: ID 8564:1000
Bus 001 Device 002: ID 04b4:6570
Bus 002 Device 001: ID 1d6b:0003
usb 1-1.3: new high-speed USB device number 3 using xhci-hcd
scsi host0: usb-storage 1-1.3:1.0
scsi 0:0:0:0: Direct-Access     JetFlash Transcend 32GB   1100 PQ: 0 ANSI: 6
sd 0:0:0:0: [sda] 59725824 512-byte logical blocks: (30.6 GB/28.5 GiB)
 sda: sda1
sd 0:0:0:0: [sda] Attached SCSI removable disk
```

At that date vfat was not loaded at boot: before `insmod /lib/modules/fat.ko; insmod /lib/modules/vfat.ko`, `mount -o ro /dev/sda1` failed with `Invalid argument`, and `/proc/filesystems` listed no vfat. After it:

```text
/dev/sda1 on /run/usb type vfat (ro,relatime,fmask=0077,dmask=0077,codepage=437,iocharset=iso8859-1,shortname=mixed,utf8,errors=remount-ro)
/dev/sda1                28.5G      4.0G     24.5G  14% /run/usb
rc=0
```

## oetd

- Kind: input event (plug/unplug) plus state
- `get`: `{"devices":[{"block":"sda","size_bytes":30579621888}]}` (oetd/src/backend/usb.rs:23). The port and VID:PID are not reported yet (known gap, usb.rs:2).
- `get`: each device also has `"mount":"/run/usb/sda1"` or `null`.
- `set`: `mount` (first stick, vfat or ext4, rw,noexec,nosuid,nodev at `/run/usb/<partition>`) and `unmount`
  ([oetd-apps.md](../oetd-apps.md) §2, issue #7). Always with an explicit `-t`: BusyBox autodetect reaches yaffs,
  which mounted the eMMC `rootfs` MTD instead of the stick on 2026-10-28.
- Screen tile: a USB indicator, lit while a mass-storage device is present

## Known limits

- No exFAT or NTFS in the kernel: sticks formatted exFAT (common above 32 GB) will not mount.
- Only one stick on one hub port was tested. Hub power GPIO87 was not toggled.
