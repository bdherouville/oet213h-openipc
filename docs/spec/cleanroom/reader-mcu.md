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

See the section below for the items settled by disassembling it.

## Reader firmware command set (from card_reader_app.bin)

Dirty-side analysis of the MCU application image the stock updater writes on UART4.
Artifact: `card_reader_app.bin`, 11593 bytes, md5 `8b2a8736d6ef7951c33eef1b6356f0e9`, 8051 code.
Addresses below are **file offsets**. The image carries a 1-byte prefix: code address `X`
lives at file offset `X+1`, so an `LJMP`/`LCALL`/jump-table operand `T` is a code address and
its body begins at file `T+1`. The serial-interrupt vector (code `0x0023`) is the `LJMP 0x246C`
at file `0x0024`, which confirms the prefix. Evidence IDs F1..F13 are file offsets in this image.

### F-evidence

| ID | Offset | Fact |
| --- | --- | --- |
| F1 | 0x248D | serial RX ISR: each received byte is read from `SBUF` and passed to the frame parser; TX is interrupt-driven from a ring buffer (`SBUF` write at 0x24AC, index at XRAM 0x14A, buffer base code 0x0142) |
| F2 | 0x22C9–0x2333 | frame parser (state machine, no disassembly reproduced here). Byte 0 (header) is accepted only if it is one of **0xFF, 0xD1, 0xDE, 0xFA** (four `ADD A,#imm`/`JZ` tests at 0x22DE–0x22EC); byte 1 = cmd; byte 2 = len; expected total = len + 4 (0x22FA, `len+4`); bytes buffered at XRAM 0x85+. On completion a busy flag (bit 0x20.0) is set and blocks all further RX until the main loop consumes the frame |
| F3 | 0x2C7C | main-loop consumer: when the busy flag is set it calls the frame processor (code 0x0A9A → body 0x0A9B) with a pointer to XRAM 0x85 and the total length, then clears the flag |
| F4 | 0x0A9B–0x0AEF | frame processor: recomputes the checksum as the sum of bytes from cmd through the last data byte (mod 256) into XRAM 0x55, then switches on the **cmd byte** (frame[1]) through a Keil jump table |
| F5 | 0x0AF2 | the jump table (data): case→handler pairs decode to the command set in the table below; default handler = code 0x0D93 (frame ignored) |
| F6 | 0x0B14–0x0B5C | cmd 0xA8 handler builds and sends a 5-byte reply from XRAM 0x4B; the version byte is the literal **0x06** written to XRAM 0x53 at 0x0AB1/0x0AB3 |
| F7 | 0x0B99–0x0BC9 | cmd 0xF1 handler: requires total length 5, re-validates the checksum, reads the one data byte (frame[3]); data **0x01→index 0, 0x02→index 1, 0x03→index 2**, any other value falls through to the error path 0x0D93 (no action); then `LJMP 0x1BE8` (LED setter) |
| F8 | 0x1BE9–0x1C90 | LED setter: switches on the colour index (0/1/2) and the previous state, driving three logical output lines **11, 12, 13 (0x0B/0x0C/0x0D)** to level 0/1 via the pin helper at code 0x2D3E→0x1DE6. The three lines behave as an R/G/B set (inferred) |
| F9 | 0x000F–0x0023 | code 0x000E (target of the cmd 0xF0 handler) calls the LED setter three times with indices 0,1,2 at level 1 — i.e. it re-initialises all three LED lines (LED reset/default) |
| F10 | 0x0CB4–0x0CEF | cmd 0xF3 handler: requires length 5, validates checksum, writes the data byte to an output and holds it ~500 ms (delay arg 0x01F4 at 0x2B7A) then clears it — a **timed output pulse** whose physical load (buzzer vs. relay/strike) is UNKNOWN |
| F11 | 0x0CF2–0x0D57 | cmd 0xF4 handler: requires length 5, validates checksum, reads the data byte and sets an internal mode variable (XRAM 0x83) to 0/1/2 for data 1/2/3; produces no output |
| F12 | 0x0939–0x095F | reader→host card report is built here: frame type **0x20**, length 4, UID copied from XRAM 0x63; a card-type/ATQA value is compared against 0x0E (0x095A) and takes a different branch (longer-UID / type handling, inferred) |
| F13 | 0x0B2E, 0x0B33, 0x0C16, 0x0C62, 0x0D58 | handlers for cmds 0xD1, 0xDE, 0xF2, 0xF6, 0xF5: each validates length/checksum and either emits an ack-style reply (0xDE) or sets a pending-action record (XRAM 0x84/0xC5/0xDA/0x82/0x83) consumed elsewhere; their end effects were not resolved |

### Host → reader command table

Every command is checksum-validated by the reader (sum of cmd..last-data-byte must equal the
trailing byte); a bad checksum or wrong length routes to the error path (code 0x0D93) and the
frame is silently dropped (F4, F7). Unlike the SoC RX path (which does not check the sum, R3),
the reader **does** check it on inbound commands.

| Cmd | Total len | Data | Meaning | Frame | Reply | Source |
| --- | --- | --- | --- | --- | --- | --- |
| 0xA8 | 4 | — | version query | `FF A8 00 A8` | `FF A8 01 06 AF` (version 0x06) | F5,F6 |
| 0xF1 | 5 | 01/02/03 | LED set: 01 red, 02 green, 03 third colour (blue, inferred); other values ignored | `FF F1 01 0x F?` | none | F5,F7,F8 |
| 0xF0 | 4 | — | LED reset: re-drives all three LED lines (returns LED to its default; inferred = blue) | `FF F0 00 F0` | none (inferred) | F5,F9 |
| 0xF3 | 5 | 1 byte | timed output pulse: output = data for ~500 ms then cleared; load UNKNOWN (buzzer or relay) | `FF F3 01 dd ss` | UNKNOWN | F5,F10 |
| 0xF4 | 5 | 01/02/03 | sets an internal mode variable to 0/1/2; no output; purpose UNKNOWN | `FF F4 01 0x ss` | none | F5,F11 |
| 0xD1 | var | UNKNOWN | handler jumps to a routine at code 0x2927; effect UNKNOWN | — | UNKNOWN | F5,F13 |
| 0xDE | var | UNKNOWN | builds and sends an ack/echo-style reply frame of type 0xDE | — | `FF DE ..` frame (inferred) | F5,F13 |
| 0xF2 | 5 | 1 byte | sets a pending-action record (0x84=5, 0xC5=2) with the data; effect UNKNOWN | — | UNKNOWN | F5,F13 |
| 0xF5 | 4 | — | sets a pending-action record (0x84=5, 0xC5=1, 0xDA=1); effect UNKNOWN | — | UNKNOWN | F5,F13 |
| 0xF6 | 6 | 2 bytes | sets a pending-action record (0x84=5, 0xC5=2) with the data; effect UNKNOWN | — | UNKNOWN | F5,F13 |

Notes:

- **No command is a dedicated beep.** The only output-producing commands are 0xF1/0xF0 (LED)
  and 0xF3 (a single ~500 ms timed pulse, F10). Whether 0xF3's pulse drives the buzzer or a
  door/relay line is UNKNOWN; it is not a count-of-beeps or duration-of-beep command. The beep
  the OET-213H emits on each card read is produced autonomously by the reader (consistent with
  the measured behaviour), independent of any host command.
- **LED values:** only data 0x01 (red), 0x02 (green) and 0x03 (third colour) are honoured by
  0xF1; any other value is ignored (F7). 0x03 is a defined third colour — blue, inferred, since
  the setter drives three R/G/B lines (F8) and the measured default is blue. A distinct "off"
  value was not found on 0xF1; 0xF0 re-initialises the LED to its default (inferred blue, F9).
  How long red/green persist before the reader reverts is still UNKNOWN (no revert timer was
  located in the command path).
- The header byte may also be **0xD1, 0xDE or 0xFA**, not only 0xFF (F2). Stock uses 0xFF.

### Reader → host frames

- `FF 20 04 UID[4] sum` on each read is generated by the card path (F12), matching the measured
  frame and R3/R4. Replies to commands are the version reply (F6) and the 0xDE ack frame (F13);
  all outbound frames start 0xFF and carry the trailing checksum.
- A card-type/ATQA comparison against 0x0E exists (F12) and takes a separate branch, which may
  correspond to a longer-UID or different-type card report — **inferred, not confirmed**.
- 7-byte and 10-byte UID frames, tamper frames and error-status frames: no distinct generator
  was identified. UNKNOWN whether the MCU ever emits them.

### Dangerous commands and do-not-send list

No flash-erase/write, key-change, config-persistence or bootloader-entry command exists **inside
this APROM application's command set.** Flashing is a separate Nuvoton ISP (LDROM) mechanism
driven by the `isp_nuv` tool's own protocol (R10, R11), which this image's parser does not
implement; those ISP entry frames were not extracted and remain UNKNOWN (do not send them).

Within the application, several commands set pending-action records or drive outputs whose full
effect was not resolved. Conservative clean-room guidance — only two commands are understood and
safe:

- **Safe to send:** `0xA8` (version query) and `0xF1` with data `0x01`/`0x02`/`0x03` (LED).
  `0xF0` (LED reset) is very likely safe (inferred).
- **Do NOT send** (effect unresolved; may drive relays/strike outputs, change reader mode, or
  trigger pending actions): **0xD1, 0xDE, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6**, and any command byte
  not in the table (default path, F5). In particular 0xF3 drives a ~500 ms output pulse of an
  unknown physical load — treat as potentially a lock/relay actuation until confirmed.

### Timing

- **Inter-byte timeout: none in firmware.** The parser is a pure byte-count state machine (F2);
  a partial frame leaves the parser waiting indefinitely for the remaining bytes. A desynchronised
  or over-long frame is only caught by the per-handler length/checksum check, which drops it.
- **Command spacing:** on frame completion the parser sets a busy flag that blocks all further RX
  until the main loop consumes the frame (F2, F3). The host must therefore let the reader finish
  processing (and, for a query, send its reply) before the next frame. No minimum-spacing timer
  was found; inferred safe practice: for `0xA8` wait for the 5-byte reply; for fire-and-forget
  `0xF1`/`0xF0` wait at least one frame time plus the reader's loop period (a few ms, inferred).
- Version-query reply is 5 bytes; no host-side timeout is defined by the reader.

### Pin facts (inferred)

- LED: logical output lines **11, 12, 13** (0x0B/0x0C/0x0D), driven through the pin helper at
  code 0x2D3E→0x1DE6, behaving as an R/G/B set (F8). These are logical indices into the
  firmware's pin table, not necessarily physical port.bit numbers — **inferred**.
- Buzzer pin: not identified. If 0xF3's pulse (F10) is the buzzer, its line is the output that
  handler drives, but that line was not resolved — **UNKNOWN**.

### Version check

The firmware reports **version 0x06**: the `0xA8` reply byte is the literal 0x06 written at file
0x0AB1/0x0AB3 (F6), and the assembled reply is `FF A8 01 06 AF` — byte-identical to the frame
measured on the board. This image is therefore the one running on the unit (version 0x06).
