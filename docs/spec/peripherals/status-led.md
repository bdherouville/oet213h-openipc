# Status LED under the screen (`status-led`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | multicolour LED driven by the card-reader MCU (not a SoC GPIO) | measured; stock boot log: no run-LED GPIO (`no [gstGreenRunLedGpio] led pin`, E#stock-boot) |
| Bus | the same UART4 link as the reader: `/dev/ttyAMA1`, 19200 8N1 | measured |

## Protocol (SoC → reader), measured

The framing is the reader's: `FF cmd len data… sum`, where sum is the sum of the bytes from cmd to the last data byte, modulo 256.

| Frame | Effect |
| --- | --- |
| `FF F1 01 01 F3` | LED red |
| `FF F1 01 02 F4` | LED green |
| `FF F1 01 03 F5` | LED blue |
| `FF F0 00 F0` | LED back to the default (blue) |

The MCU sends no reply to these frames. **The default colour is blue** (observed by the user, 2026-10-25). An earlier RE run noted that the LED goes back to blue by itself after a command; the time it takes has not been measured.
From the reader firmware spec ([cleanroom/reader-mcu.md](../cleanroom/reader-mcu.md)): there is no off value. `F1 03` and `F0` were inferred there and are now measured (see Evidence). The reader blocks reception until it has processed a frame, so wait a few ms between frames.

## Smoke test

```sh
tools/oet run "T=/dev/ttyAMA1; stty -F \$T 19200 cs8 -cstopb -parenb raw -echo; printf '\377\361\001\001\363' > \$T; sleep 4; printf '\377\361\001\002\364' > \$T"
# a human watches the LED: red, then green
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, RAM image `oet213h-ram-media.uImage` (boot_id `9128340f-…`, not the first test since boot).

```text
sent_red
sent_green
0          <- bytes received from the reader during the 10 s: no reply
```

Observed by the user at the panel: "Rouge puis vert".

2026-10-25, same unit and boot, red → `F1 03` → red → `F0`, 4 s apart, reader RX captured meanwhile:

```text
sent_red
sent_blue_03
sent_red
sent_reset_F0
0          <- bytes received from the reader: no reply
```

User: "Led test OK", then "Led turned back blue" (after `F0`).

## oetd

- Kind: output command
- `set`: `red | green | blue | default` (`default` sends `FF F0 00 F0`)
- `get`: the last colour set, as tracked by oetd, since the MCU does not report it
- Screen tile: a coloured dot matching the last command

## Known limits

- oetd must own `/dev/ttyAMA1` alone: the reader events (cmd `0x20`) and the LED commands share the link.
