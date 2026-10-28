# Buzzer (`buzzer`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | buzzer driven by the card-reader MCU (not a SoC GPIO; stock `wgcard_buzzer_out` is undefined on B09) | spec [cleanroom/reader-mcu.md](../cleanroom/reader-mcu.md); measured |
| Bus | the reader UART: `/dev/ttyAMA1`, 19200 8N1 | measured |

## Protocol (SoC → reader)

Framing `FF cmd len data… sum` (sum = cmd..last data byte, mod 256), as for the [status LED](status-led.md).

| Frame | Effect |
| --- | --- |
| `FF F3 01 01 F5` | one beep, ~500 ms (pulse length from the firmware spec; heard, not timed) |

The MCU sends no reply. The reader also beeps on its own on each card read.
Data values other than `01` were not tried; the firmware copies the data byte to an output, so other values may drive other lines.

## Smoke test

```sh
tools/oet run "T=/dev/ttyAMA1; stty -F \$T 19200 cs8 -cstopb -parenb raw -echo; printf '\377\363\001\001\365' > \$T"
# a human listens: one beep
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, RAM image `oet213h-ram-media.uImage`. First run (not a fresh boot), three frames 3 s apart, reader RX captured:

```text
sent_F3_01_1
sent_F3_01_2
sent_F3_01_3
0          <- bytes received from the reader: no reply
```

User: "C'est le buzzer".

Fresh boot (`tools/oet boot`, boot_id `25084796-7e3b-4a8d-ac13-d1f5a4739e98`, console `OET_MEDIA ok`), one frame:

```text
sent_F3_01
0
```

Same boot, one more frame on request:

```text
25084796-7e3b-4a8d-ac13-d1f5a4739e98
sent_F3_01
```

User: "Oui, le buzzer fonctionne".

## oetd

- Kind: output command
- `set`: `beep` (sends `FF F3 01 01 F5`; one ~500 ms beep)
- `get`: none (the MCU reports nothing; the autonomous beep on card read is not signalled either)
- Screen tile: bell icon that flashes on each `beep`

## Known limits

- Beep length is fixed by the firmware (~500 ms); no tone or duration control. What data values other than `01` drive is unknown (the firmware copies the byte to an output).
- `/dev/ttyAMA1` is shared with the reader and the LED: oetd must own it alone.
