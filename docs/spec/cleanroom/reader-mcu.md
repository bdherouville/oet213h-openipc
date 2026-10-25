# Card-reader MCU: command set and buzzer mechanism (clean-room spec)

Dirty-side specification. It contains facts, byte tables and prose rules only, with no vendor code.
Unit: product profile QPTSV2R2B09, OET-213H-WH, HardVer `ENC-0302C2S4`.
Reader link: SoC UART4 (`0x120a4000`), 19200 8N1, frames `FF cmd len data… sum` with
sum = (cmd + len + data bytes) mod 256.

## Evidence

| ID | Artifact (sha256 prefix) | Location | Fact |
| --- | --- | --- | --- |
| R1 | libiware.so (84358859) | `IW_ACS_LinkLight`, file 0xcd144 (Ghidra 0xdd144); templates at file 0x17fbb0 / 0x17fbb8 | the only two SoC→reader frames in the stock tree: `FF F1 01 01 F3` and `FF F1 01 02 F4`, 5 bytes each, sent with `DRV_ComSend` on the serial port whose device type is 0x70; log strings "Open Red light fail" / "Open Green light fail" (iw_acs_face.c:0x1186 / 0x1173) |
| R2 | libiware.so | `IW_ACS_GreenLightBlink`, Ghidra 0x158dc8 | the UART light path runs only when manuinfo HardVer contains `ENC-0302C2K2`; any other ENC board uses `DRV_SetRunLightStatus` (kgpio ioctl 0x8030) for slots 1/2/3 and a 2000 ms one-shot timer that restores slot 3 |
| R3 | libiware.so | `IW_DealICCardMsg`, Ghidra 0x113a48; header at file 0x1854f0 | a reader frame is accepted when it starts `FF 20 04` and is at least 8 bytes; UID = bytes 3..6, printed as byte6 byte5 byte4 byte3 (reversed). The checksum is not checked there |
| R4 | libiware.so | `IW_MsgRecvDetectorData`, Ghidra 0x114068 | the reader is serial device type 0x70; type 0x70 is passed only to R3. No other reader frame type is parsed |
| R5 | libiware.so | `IW_BuzzerControl` (Ghidra 0x157ee4), `IW_BuzzerAlternate` (0x14ed94), `IW_DealCardResult` (0x159d54) | the buzzer is driven by `DRV_SetSwitchOut(7, level)`, toggled from a timer. It is never a UART frame |
| R6 | libdriver.so (a04356b5) | `SetSwitchOut` 0x3b710, `SetCardReaderWiegandOk/Err/Buzzer` 0x3bef8 / 0x3c0ec / 0x3c2e0, `GetCardReaderTamperAlarm` 0x3bc10 | all are ioctls on the kgpio fd: 0x2045 (switch channel, value), 0x2051 ok, 0x2052 err, 0x2053 buzzer, 0x2048 tamper read (1 → no alarm, 0 → alarm), 0x8030 run LED |
| R7 | readelf over every stock lib/bin | dynamic imports | `DRV_SetCardReaderWiegandOk/Err/Buzzer` are imported by **nothing**. `DRV_GetCardReaderTamperAlarm` is imported by libiware only (`IW_Deal_ICTamperState`) |
| R8 | kgpio.ko (de66ca27 and 427afd5e) | `gpiodev_unlocked_ioctl`; decode with `docs/spec/tools/decode_gpio.py` | switch channel 6 → table slot 115 (`wgcard_ok_out`), 7 → slot 117 (`wgcard_buzzer_out`), 8 → slot 118 (`wgcard_error_out`); 0x2048 reads slot 116 (`wgcard_tamp`). A slot whose gpio is -1 returns an error ("Switch GPIO Not Defined!") |
| R9 | kgpio.ko, both builds | profile tables | `gstGpioQPTSV2R2B09` has **no** wgcard_*, run_led_* or active_led entry. Builds agree |
| R10 | isp_nuv (b6442bcc) | `CardReader_Get_Version` Ghidra 0x1284c; tx template at 0x158fc | version query `FF A8 00 A8` (4 bytes), reply 5 bytes, version = reply byte 3 |
| R11 | init.sh:98–99 | | `isp_nuv … card_reader_app.bin -U /dev/ttyAMA4 -B 19200` runs only when manuinfo ENC is `0302C28M` or `0302C2GK` |

## 1. SoC → reader-MCU commands

| Cmd | Len | Data | Meaning | Frame | Reply | Source |
| --- | --- | --- | --- | --- | --- | --- |
| 0xF1 | 1 | 0x01 | LED red | `FF F1 01 01 F3` | none (measured) | R1 |
| 0xF1 | 1 | 0x02 | LED green | `FF F1 01 02 F4` | none (measured) | R1 |
| 0xA8 | 0 | — | read application version | `FF A8 00 A8` | 5 bytes, version in byte 3 (inferred layout `FF A8 01 ver sum`) | R10 |

- Blue, off, and "return to default": no stock frame exists. Whether `F1` with data 0x00 or 0x03 gives blue/off is UNKNOWN. Stock never sends a restore frame on the UART path, so the reader presumably reverts to blue on its own; the delay is UNKNOWN (inferred).
- Buzzer: **no buzzer command exists in any stock SoC binary.** No short-beep or long-beep frame can be given. Whether the MCU firmware accepts one is UNKNOWN.
- Configuration commands: none in stock, apart from the ISP bootloader entry sequence in isp_nuv (`Card_Reader_Jump_To_LD`, `Card_Reader_Locate_LD_AP`, `CardReader_Update`). Those bytes were not extracted (UNKNOWN). Do not send them: they put the MCU into its loader.

## 2. Reader → SoC frames

- Only `FF 20 04 UID[4] sum` is handled by stock (R3, R4).
- Tamper, status, error, version-unsolicited, 7-byte or 10-byte UID frames: none are parsed in stock. UNKNOWN whether the MCU sends them.
- The tamper input in stock is a GPIO (`wgcard_tamp`), not a UART frame (R6, R8). It is absent on QPTSV2R2B09 (R9).

## 3. What `DRV_SetCardReaderWiegand*` and the buzzer drive

- `DRV_SetCardReaderWiegandOk`, `Err` and `Buzzer` are kgpio ioctls 0x2051/0x2052/0x2053 on the GPIO slots `wgcard_ok_out`/`wgcard_error_out`/`wgcard_buzzer_out`. These are lines to an **external Wiegand reader**, not UART frames (R6, R8). Nothing in stock calls them (R7).
- The application buzzer (`IW_BuzzerControl`) drives switch channel 7, which is the same `wgcard_buzzer_out` slot (R5, R8). The pattern is N beeps, toggling every T ms: card result (`IW_DealCardResult`) gives 3 × 100 ms for result 0 and 2 × 100 ms for result 1; the ID-card path gives 1 × 200 ms. Which result value means success is UNKNOWN. This path runs only when the config flag "ReaderCtrl" is set.
- GPIOs by profile (both kgpio builds):

| Profile | wgcard_ok_out | wgcard_tamp (in) | wgcard_buzzer_out | wgcard_error_out |
| --- | --- | --- | --- | --- |
| QPTSV2R2B10, DIPCV1R2B51, DIPCV1R2B51_1 | gpio 25 (GPIO3_1) | gpio 88 (GPIO11_0) | gpio 91 (GPIO11_3) | gpio 24 (GPIO3_0) |
| DFDMV1R1B03 | gpio 14 (GPIO1_6) | gpio 88 | gpio 89 (GPIO11_1) | gpio 13 (GPIO1_5) |
| QPTSV2R3B02 | — | — | gpio 9 (GPIO1_1) | — |
| **QPTSV2R2B09 (this unit)** | — | — | — | — |

All outputs start high (flags 2); the active level comes from a config value (`gstIWAllCfg`), and its value is UNKNOWN.

**This unit:** QPTSV2R2B09 has no buzzer GPIO (R9), and the stock UART path sends only LED colours (R1). In stock, the beep inside the OET-213H comes from the reader MCU alone, autonomously on each card read. The SoC has no stock means to sound it: on this profile `IW_BuzzerControl` fails on "Switch GPIO Not Defined". Stock also does not send the F1 frames on this unit, because HardVer is ENC-0302C2S4 and not ENC-0302C2K2 (R2). The F1 frames work on this unit (measured), but stock does not use them.

## 4. Timing and initialisation

- No init or handshake is needed for F1: stock sends F1 at any time, with no prior frame (R1); measured working cold.
- Stock reads no reply after F1 (R1 sends and checks only the write count).
- Minimum spacing between commands: none is enforced in stock. UNKNOWN. Inferred safe value: at least one frame time (5 bytes at 19200 baud ≈ 2.6 ms) plus margin. Suggest at least 20 ms (inferred, not measured).
- Version query `FF A8 00 A8` expects a 5-byte reply; the timeout used by isp_nuv was not extracted (UNKNOWN).

## UNKNOWN summary

- F1 data values other than 01 and 02 (blue, off), and how long red or green persist before the reader reverts.
- Any UART buzzer command, and therefore any beep frame.
- Reader→SoC frames other than cmd 0x20.
- The ISP loader entry frames, and the version-query timeout.
- MCU part (Nuvoton per the tool name `isp_nuv`; inferred N76E003-class 8051 from `card_reader_app.bin`, which starts with LJMP opcodes).
- The firmware `card_reader_app.bin` (11593 bytes, 8051 code) was not disassembled. Its command parser would settle the items above.
