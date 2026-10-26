# oetd OTA

Layer L2. Status: **spec + implemented**; the checks are verified on the board, the install is not
yet (§4).

Stock U-Boot boots the eMMC `kernel` partition: `bootcmd=mmc read 0 82000000 8800 8000;bootm 0x82000000`
(16 MiB at 17 MiB, [README.md](README.md) "Flash / eMMC layout"). The platform RAM image, the one
`tools/oet boot` sends by TFTP, boots the same way from `0x82000000`. An OTA update is therefore that
image written into `kernel`. U-Boot, its env (`bootcmd` included), `kernel_bak` and every other
partition are never written. Recovery through `tools/oet boot` (Ctrl-C at autoboot, TFTP) stays available.

## 1. The update file

The `uImage` of a platform build (`build/oet213h-<ts>-ram/images/uImage`), copied with its sha256
into `build/ota/oet213h-ota-<ts>.uImage`. It checks itself:
- uImage magic, header CRC and data CRC (zlib CRC-32, as mkimage);
- name `OET-OS-RAM:…`;
- at most 16 MiB, the size of `kernel` and what U-Boot reads;
- no bytes after the image.

## 2. Requests (socket only)

Neither the editor's CGI nor the MCP tools pass `ota`.

| Request | Reply / effect |
| --- | --- |
| `ota get` | `{"ok":true,"kernel":{"name","bytes"} or null,"prev":{…} or null}`: the image in `kernel` and the one kept on oet-data |
| `ota check <file>` | §1, nothing written: `{"ok":true,"name":…,"bytes":…}` |
| `ota install <file>` | §1, then §3: `{"ok":true,"name","bytes","kept","next":"reboot to run it"}` |
| `ota rollback` | writes `ota/kernel.prev` back, after the same steps: the replaced image becomes the new `kernel.prev`, so a rollback can be undone |

## 3. Install steps

1. `/dev/mmcblk0` must be the soldered eMMC (`/sys/block/mmcblk0/device/type` = `MMC`).
2. The image now in `kernel`, if it is a valid uImage, is saved as `oet-data/oetd/ota/kernel.prev`
   (0600, through `data::with_rw`). Area `ota/` has its own 16 MiB cap.
3. The new image is written at byte 17,825,792 (sector 0x8800), then fsync.
4. The page cache is dropped, so the read-back comes from the eMMC; the bytes must match. On a
   mismatch, the reply says not to reboot.
5. Nothing reboots by itself.

Delivery: stage the file in `/tmp` (`tools/oet push`, or from a USB disk), then
`echo "ota install /tmp/ota.uImage" | nc -U /run/oetd.sock`. The first install has to run from a
RAM-booted image that has `ota`.

## 4. Evidence

Host: `cargo test`, `ota::tests::images`:
- the CRC-32 check value `0xCBF43926`;
- a bad header or data byte, a cut file, trailing bytes and a non-platform name are refused;
- with no eMMC, `install` stops before any write.

Board, RAM image `oet213h-1793051113-ram` (14,034,600 B, sha256 `44bc243a…`), fresh boot; reads only:

```text
ota get                           {"ok":true,"kernel":{"name":"Linux-4.9.37","bytes":11408520},"prev":null}   (5 s)
ota check /tmp/ota.uImage         {"ok":true,"name":"OET-OS-RAM:9c7cb2c6719bf5fca7d9","bytes":14034600}
ota check /run/data/oetd/ui.conf  {"ok":false,"error":"not a uImage"}
/sys/block/mmcblk0/device/type    MMC
dd if=/dev/mmcblk0 bs=1M skip=17 count=2   0.60 s
```
