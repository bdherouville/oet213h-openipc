# Touchscreen, Goodix GT911 (`touch`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | Goodix GT911, firmware version 1060 | measured (dmesg `Goodix-TS 3-005d: ID 911, version: 1060`) |
| Bus | I²C3 (0x120b3000), address 0x5d | measured |
| GPIOs | touch_int GPIO19 (in), touch_reset GPIO51 (out-high) | vendor-firmware E#gpio-table |

## Linux interface

| Item | Value |
| --- | --- |
| Driver | `goodix` (built in), on the interrupt: GPIO19 = GPIO2_3, pl061 at 0x120d2000, IRQ 84 (ram-boot.dtsi); the read waits up to 20 ms for the buffer-ready bit (kernel.patch) |
| Device node | `/dev/input/event0` ("Goodix Capacitive TouchScreen"), also `mouse0` |
| Events | multitouch type B: `ABS_MT_SLOT`, `ABS_MT_POSITION_X/Y` (0x35/0x36), `ABS_MT_TOUCH_MAJOR`, `ABS_MT_WIDTH_MAJOR`, `BTN_TOUCH`, single-touch `ABS_X/Y` |
| Coordinates | panel pixels, portrait 600×1024 (sample: x=155 y=925) |

## Smoke test

```sh
tools/oet run -t 80 "cat /dev/input/event0 > /run/touch.bin & P=\$!; sleep 60; kill \$P; wc -c < /run/touch.bin; od -An -tx2 -w16 /run/touch.bin | head -12"
# a human touches the screen during the 60 s
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, after a fresh boot (`tools/oet boot oet213h-ram-media.uImage`, boot_id `25084796-7e3b-4a8d-ac13-d1f5a4739e98`). Input device:

```text
N: Name="Goodix Capacitive TouchScreen"
S: Sysfs=/devices/platform/soc/120b3000.i2c/i2c-3/3-005d/input/input0
H: Handlers=mouse0 event0
Goodix-TS 3-005d: ID 911, version: 1060
```

Capture while the user touched the screen (8768 bytes = 548 `input_event` of 16 bytes; columns: sec, usec, type, code, value):

```text
8768
 9226 0000 d5cf 000a 0003 0039 0000 0000     <- ABS_MT_TRACKING_ID 0
 9226 0000 d5cf 000a 0003 0035 009b 0000     <- ABS_MT_POSITION_X 155
 9226 0000 d5cf 000a 0003 0036 039d 0000     <- ABS_MT_POSITION_Y 925
 9226 0000 d5cf 000a 0003 0030 0031 0000
 9226 0000 d5cf 000a 0003 0032 0031 0000
 9226 0000 d5cf 000a 0001 014a 0001 0000     <- BTN_TOUCH down
 9226 0000 d5cf 000a 0003 0000 009b 0000
 9226 0000 d5cf 000a 0003 0001 039d 0000
 9226 0000 d5cf 000a 0000 0000 0000 0000     <- SYN_REPORT
 9226 0000 98db 000b 0003 0035 01b0 0000
 9226 0000 98db 000b 0003 0036 038e 0000
 9226 0000 98db 000b 0003 0030 0027 0000
```

An earlier 50 s capture got 0 bytes: the user had not touched yet.

## oetd

- Kind: input events
- `get`: `{ "down": bool, "x": int, "y": int }` (last contact; first slot only)
- `set`: none
- Screen tile: a dot drawn at the last touch position

## Known limits

- Multi-touch beyond slot 0 not tested.
- Interrupt mode (2026-10-29, #10). 4.9's goodix read 0x814E once per interrupt and dropped the report
  when bit 7 (buffer ready) was not set yet; the GT911 raises INT a few ms before. The first IRQ binding
  therefore lost most reports and every finger-up (OPEN_QUESTIONS.md). The backported upstream wait (up to
  20 ms, 1-2 ms sleeps, IRQ mode only; a timeout reports nothing instead of a release) fixed it. Board,
  kernel `46418bee…` on the eMMC, after a fresh boot:
  ```text
   84:          0          0     pl061   3 Edge      gt911
  Goodix-TS 3-005d: ID 911, version: 1060
  input: Goodix Capacitive TouchScreen as /devices/platform/soc/120b3000.i2c/i2c-3/3-005d/input/input0
  (no `poll` attribute under /sys/class/input/input0)
  ```
  A user drew 3 strokes and a fast squiggle on an `ink` (RAM boot of the same build): 135 IRQs, 4 separate
  strokes, largest jumps 47-80 px (polled: up to 138 px). The user: "Far better. Responsiveness, and it
  smoothed the drawing."
