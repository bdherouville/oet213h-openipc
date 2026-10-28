# Card reader, RFID MF 13.56 MHz (`rfid`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | separate card-reader MCU (firmware `card_reader_app.bin` in stock), MF/Mifare 13.56 MHz; MCU part unknown | datasheet ("Carte de proximité MF (13.56 MHz)"); vendor-firmware (stock init.sh:99) |
| Bus | SoC UART4 at `0x120a4000`, 19200 8N1; pinmux 0x111f0000/0x111f0004, function 0x32 | measured; dts ram-boot.dtsi; stock init.sh:99 (`-U /dev/ttyAMA4 -B 19200`) |
| Linux node | `/dev/ttyAMA1` in the native kernel (`/dev/ttyAMA4` in stock) | measured |
| Feedback | the reader beeps and/or changes the LED on its own when it reads a card | observed by the user, 2026-10-25 |

## Protocol (reader → SoC), measured

The reader sends one unsolicited frame per read, and repeats it while the card stays in the field.

| Byte | Value | Meaning |
| --- | --- | --- |
| 0 | `0xFF` | start of frame |
| 1 | `0x20` | command: card read |
| 2 | `0x04` | data length |
| 3–6 | UID | 4-byte card UID. A phone sends a random UID, which starts with `0x08` as ISO 14443 random NFCID1s do |
| 7 | checksum | sum of bytes 1 to 6, modulo 256 |

Version query (SoC → reader), measured 2026-10-25: send `FF A8 00 A8`, get `FF A8 01 06 AF` back, which is **reader firmware version 0x06** (sum `A8+01+06 = AF`).
The reader went on reading cards normally afterwards (8 identical badge frames in 15 s). The command comes from the stock MCU updater
(spec [cleanroom/reader-mcu.md](../cleanroom/reader-mcu.md)); none of the other updater frames is to be sent.

The same framing (`FF cmd len data… sum`) matches the LED command `FF F1 01 01 F3` (red), noted in an earlier RE run (not re-verified).

## Smoke test

```sh
tools/oet run "stty -F /dev/ttyAMA1 19200 cs8 -cstopb -parenb raw -echo; timeout 20 cat /dev/ttyAMA1 > /run/rfid.bin; hexdump -C /run/rfid.bin"
# present a card 2-3 times during the 20 s
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, RAM image `oet213h-ram-media.uImage` (boot_id `9128340f-…`, cold boot; not the first test since boot).
The reader was only listened to; nothing was sent.

Phone (NFC), 12 frames in 20 s, a random UID each time (first frames):

```text
00000000  ff 20 04 08 f9 7c 8a 2b  ff 20 04 08 d2 9e 9c 38  |. ...|.+. .....8|
00000010  ff 20 04 08 21 3c 0c 95  ff 20 04 08 c9 df b5 89  |. ..!<... ......|
```

Fixed badge, 6 identical frames in 20 s. The UID is partly masked here because it is the user's access badge; the checksum matched the full UID:

```text
00000000  ff 20 04 44 b9 xx xx 01  ff 20 04 44 b9 xx xx 01
```

Checksums: phone `20+04+08+f9+7c+8a = 0x22B → 2b`, and the badge's full frame also sums correctly.

## oetd

- Kind: input event
- Event: `{ "id": "rfid", "uid": "44b9…", "len": 4, "random": bool }`. `random` is true when the UID starts with `0x08`; oetd de-duplicates the repeats sent while the card stays in the field
- `set`: none, rfid is read-only (oetd/src/backend/mod.rs:75). The reader's LED and beep are the `status-led` and `buzzer` ids.
- Screen tile: card icon showing the last UID (masked in the UI) and the time of the last read

## Known limits

- Only the read frame (cmd `0x20`, 4-byte UID) has been observed. 7- and 10-byte UIDs, sector reads, and MCU commands (LED, buzzer, config) are not verified.
- The tamper input and the Wiegand echo of the reader (stock `DRV_GetCardReaderTamperAlarm` and `DRV_SetCardReaderWiegand*`) have not been looked at.
