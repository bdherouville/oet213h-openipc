# LCD backlight (`backlight`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | backlight of the 7" MIPI DSI panel ([display](display.md)) | — |
| GPIO | GPIO67 (`ctr_lcd_backlight`, bank 8 line 3), out, **active high**: 1 = lit, 0 = dark | measured (below); vendor-firmware E#gpio-table; stock `catgpiodev` `ctr_lcd_backlight: 67 OUT_HIGH` |
| Set by | stock U-Boot drives GPIO67 during the LCD bring-up ("set lcd backlight for 3516c500") and leaves it high, so it is lit when Linux starts | stock U-Boot log 2026-10-25; DTB/U-Boot analysis (LCD path ≈0x80803990) |
| Dimming | stock ioctl `DEV_LCD_BACKLIGHT_CTL`; no dimming path known. GPIO67 is plain on/off | vendor-firmware E#pwm |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | gpiolib sysfs |
| DTS node | none |
| Device node / sysfs | `/sys/class/gpio/gpio67` (already `out`, `1` after boot; exporting it does not change the level) |
| Loaded by | — |

## Smoke test

```sh
tools/oet run "G=/sys/class/gpio/gpio67; [ -d \$G ] || echo 67 > /sys/class/gpio/export; echo 0 > \$G/value; sleep 5; echo 1 > \$G/value; cat \$G/value"
# a human watches the screen go dark for 5 s
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, fresh RAM boot of `oet213h-ram-media.uImage` (boot_id `0d9f572f-b56d-4a3a-917c-63ccef1fffbb`). After export, before the test:
`out` / `1`. `/run/bl.sh`: one beep, then GPIO67 at 0 for 5 s and at 1 for 8 s, 4 times:

```text
cycle 1 gpio67=0
cycle 1 gpio67=1
cycle 2 gpio67=0
cycle 2 gpio67=1
cycle 3 gpio67=0
cycle 3 gpio67=1
cycle 4 gpio67=0
cycle 4 gpio67=1
done
1
```

User: "oui l'écran s'éteint à chaque bip".

## oetd

- Kind: output command
- `get`: `{"on": true}`
- `set`: bare words `on`, `off`, `off <1-60>` (dark for that many seconds, then lit again) (oetd/src/backend/backlight.rs:27-31)
- Screen tile: none (the screen itself shows it). oetd should switch it back on when the screen is touched, so a dark screen can always be woken.

## Known limits

- On/off only. Whether the backlight can be dimmed (PWM or a driver chip) is unknown. Inferred: no PWM channel is free for it, since pwmchip0 has 2 channels and stock uses PWM0/PWM1 for the lights (`PwmLightInit`, E#stock-boot).
