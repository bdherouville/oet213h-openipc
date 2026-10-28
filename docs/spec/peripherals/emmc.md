# eMMC (`storage`)

oetd id: `storage` (this page is `emmc.md`, not `storage.md`).

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | eMMC `004GA0`, MID 0x11, 3.69 GiB (3866624 KiB), plus two 2 MiB boot areas | measured; stock U-Boot banner |
| Bus | HIMCI 0x10100000 (`mmc0`), 4-bit at 100 MHz under stock U-Boot | measured E#emmc; stock U-Boot log 2026-10-25 |
| Layout | stock partitions from the U-Boot `bootargs`; see [README.md](../README.md) "Flash / eMMC layout" | measured E#emmc |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | himci, built in; `blkdevparts` from the command line |
| DTS node | in-tree `10100000.himci` |
| Device node | `/dev/mmcblk0`; `/dev/mmcblk0p4` = `oet-data` (from 724.5 MiB to the end, `blkdevparts=mmcblk0:16M@17825792(kernel),304M@122159104(rootfs),16M@440926208(rootfs_data),-@759693312(oet-data)`; [oetd-flash.md](../oetd-flash.md) §1; it was `p1` with the 2026-10-25 command line `blkdevparts=mmcblk0:-@759693312(oet-data)`); `/dev/mmcblk0boot0`, `/dev/mmcblk0boot1` |
| Loaded by | the kernel at boot |

## Smoke test (read-only)

```sh
tools/oet run -t 60 "dmesg | grep -E 'mmc0|mmcblk0'; dd if=/dev/mmcblk0 bs=1M count=16 2>/dev/null | md5sum; blkid /dev/mmcblk0p4"
# compare the md5 with the same 16 MiB of the host dump ../stock-firmwares/emmc-48ea63xxxxxx-20261025-full/mmcblk0-full.bin
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, fresh RAM boot of `oet213h-ram-media.uImage` (boot_id `0d9f572f-b56d-4a3a-917c-63ccef1fffbb`). Nothing was written. The output below predates the 2026-10-27 flash layout: oet-data was then `mmcblk0p1`, it is `mmcblk0p4` now.

```text
mmc0: new MMC card at address 0001
mmcblk0: mmc0:0001 004GA0 3.69 GiB
mmcblk0boot0: mmc0:0001 004GA0 partition 1 2.00 MiB
mmcblk0boot1: mmc0:0001 004GA0 partition 2 2.00 MiB
 mmcblk0: p1(oet-data)
593011e195f8f0bcb6b089a953065bf1  -        <- device, first 16 MiB
/dev/mmcblk0p1: UUID="9419e328-02db-4eb9-85e8-306298fac210" TYPE="ext4"
```

Host, the same 16 MiB of the 2026-10-25 full dump: `593011e195f8f0bcb6b089a953065bf1`, identical.

`mount -t ext4 -o ro,noload /dev/mmcblk0p1` (no journal replay, so no write):

```text
/dev/mmcblk0p1 on /run/data type ext4 (ro,relatime,block_validity,delalloc,norecovery,barrier,user_xattr)
/dev/mmcblk0p1            2.9G     87.8M      2.6G   3% /run/data
EG_Room_IP.xml  GUIFile  LangFlagEn  Log  PassRecord  TimeTemplate  ValidationTemplate  WorkLibFile  channel01  tmp
```

## oetd

- Kind: state
- `get`: `{"mounted":true,"size_bytes":…,"oetd_dir":true,"writable":true,"reason":null}` (oetd/src/backend/storage.rs:28-33; `reason` is the string from `data::blocked()` when not writable)
- Screen tile: size and mount mode (`ro`, `rw`, `unmounted`), storage.rs:27
- `set`: none. oetd writes only its device configuration directory `oet-data/oetd/`, through the write sequence of [oetd-ui.md](../oetd-ui.md) §1 (user decision 2026-10-25: device config on `oet-data`, so it survives firmware upgrades).

## Known limits

- **`oet-data` is the stock `data` partition, and it still holds the stock application's data** (`PassRecord`, `Log`, templates). Formatting it, or writing
  outside `oetd/`, destroys that data. During development, ask the user before any write, including the first oetd save. The CLAUDE.md flash rule (`mmc write`, `dd of=/dev/mmcblk*`) applies.
- Mount it read-only: a plain `ro` mount replays the ext4 journal when the superblock has `RECOVER` set, which writes. oetd checks the superblock first and uses `noload` in that case ([oetd-ui.md](../oetd-ui.md) §1).
- Write speed and wear were not measured.
