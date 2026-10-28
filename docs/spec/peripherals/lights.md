# Illumination lights, IR + white (`lights`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | white and IR LEDs on the front; they also light by themselves in the dark, through a light sensor next to U6 on the sensor board (no SoC involved) | user observation 2026-10-25 |
| GPIOs | GPIO55 = white, GPIO54 = IR; out, active high | measured (below); stock U-Boot fn ≈0x80803d74 / board_init ≈0x8080348c prints "Turn on the light" and "Turn on the infrared light" |
| Pinmux | pads 0x111F0024 (GPIO54) and 0x111F0028 (GPIO55): `0x600` = GPIO function, as stock U-Boot writes them. Our DTS set `0x601` (function 1) until 2026-10-28, and with that value PWM0/PWM1 at 100 % lit nothing | measured; stock U-Boot |
| PWM | Stock Linux dims the lights through PWM0/PWM1 (`pwm0 mux init ok`, `pwm1 mux init ok`, `PwmLightInit … Pwm val min[160] max[435]`, libdriver `DEV_LIGHT_DUTY_CTL`). The pad function value for PWM is **unknown**: function 1 does not work | stock boot log E#stock-boot; measured |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | none beyond gpiolib sysfs |
| DTS node | none; `ram-boot.dtsi` no longer claims the pads (removed 2026-10-28, they stay at U-Boot's `0x600`, oetd sets `0x600` at start anyway) |
| Device node / sysfs | `/sys/class/gpio/gpio54`, `/sys/class/gpio/gpio55`, after `devmem 0x111f0024 32 0x600; devmem 0x111f0028 32 0x600` |
| Loaded by | — |

## Smoke test

```sh
tools/oet run "devmem 0x111f0024 32 0x600; devmem 0x111f0028 32 0x600; for g in 54 55; do echo \$g > /sys/class/gpio/export; echo low > /sys/class/gpio/gpio\$g/direction; echo 1 > /sys/class/gpio/gpio\$g/value; sleep 10; echo 0 > /sys/class/gpio/gpio\$g/value; done"
# a human watches the front, the IR through a phone camera
```

## Evidence

2026-10-28, RAM image without the `oet_light_pins` node: `devmem 0x111f0024` / `0x111f0028` read `0x00000600`
(U-Boot's value, oetd rewrites the same); `set lights white 1` → `OETD lights {"white":1,"ir":0}` and the ISP
white-balance gains climb 344→373 then fall back to 342 on `white 0` (the LED is seen by the camera); `ir 1`/`ir 0`
likewise. `/sys/class/gpio/gpio54/value` reads `0` while the LED is on: the pad's input buffer does not reflect the
output at `0x600`, so the readback is not a probe; the camera reaction is.

2026-10-25, unit `48:ea:63:xx:xx:aa`, fresh RAM boot of `oet213h-ram-media.uImage` from the stock firmware (`tools/oet boot`), boot_id
`a6a8456d-4f88-4752-ba01-297895abe82c`. `/run/gl.sh` runs the smoke test above three times (1 beep before GPIO54, 2 beeps before GPIO55), then puts the pads back to `0x601`:

```text
cycle 1 gpio54 ON
cycle 1 gpio54 off
cycle 1 gpio55 ON
cycle 1 gpio55 off
cycle 2 gpio54 ON
cycle 2 gpio54 off
cycle 2 gpio55 ON
cycle 2 gpio55 off
cycle 3 gpio54 ON
cycle 3 gpio54 off
cycle 3 gpio55 ON
cycle 3 gpio55 off
done
```

User: "led blanche ok", then "Oui les leds sont bien pilotées par le gpio".

White/IR mapping, 2026-10-25, oetd with GPIO54 driven as white and GPIO55 as IR. User: "IR on / ir off activate / deactivate white led", so GPIO55 is white and GPIO54 is IR.

Before that, the same unit with the pads at `0x601` (function 1): PWM0 and PWM1 at 100 % for 10 s each, 4 cycles. User: "rien ne s'est allumé".
SC2310 frame mean, fixed AE: off 1376.6, PWM0 1373.5, PWM1 1380.9, off 1381.1.

On stock boot, user: "les lumières led s'allument et s'éteignent au boot".

## oetd

- Kind: output command
- `get`: `{"white": 0|1, "ir": 0|1}`
- `set`: `white` and `ir`, each `0` or `1`. oetd sets the two pads to `0x600` at start and owns GPIO54/55.
- Screen tile: two small indicators, white and IR, filled when on
- Dimming (`0..100`) waits until the PWM pad function is known.

## Known limits

- In the dark, the hardware light sensor turns the LEDs on regardless of the GPIOs, so `0` is not a guaranteed off.
- No dimming: the pad function that routes PWM0/PWM1 to these pads is unknown.
