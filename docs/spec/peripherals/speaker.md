# Speaker (`speaker`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | amplifier on the SoC's internal audio codec output; amp part — | — |
| Bus and address | SoC internal codec (MPP AO device 0) | inferred (contrib doorbell baresip-oetpcm used AI/AO device 0, moved to ../oet213h-doorbell/from-openipc) |
| GPIOs | **GPIO50** = gpiochip48 (base 48, 8 lines, label `120d6000.gpio_chip`) line 2. Amplifier enable, **active high**: `direction low`, wait ≥25.1 ms, `value 1` | vendor-firmware (`br-ext-oet213h/imported/reference/package/oet-hwd/speaker_gpio.h`, "physically qualified in S292") |
| Pinmux | reg `0x112f0010` must read `0x500` (GPIO function) | vendor-firmware (same file) |
| GPIO direction register | `0x120d6400`, bit 2 = GPIO50 (0 = input at rest) | vendor-firmware (same file) |
| Power / enable | off = `value 0` then `direction in`, then unexport | vendor-firmware (same file) |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | HiSilicon MPP audio modules from oet-s543-media; exact module list — |
| DTS node | — |
| Device node / sysfs / MPP API | `/sys/class/gpio/gpio50/` for the amplifier; MPP AO for PCM |
| Loaded by | — |

## Smoke test

```sh
tools/oet run "echo 50 > /sys/class/gpio/export; echo low > /sys/class/gpio/gpio50/direction; sleep 0.03; echo 1 > /sys/class/gpio/gpio50/value; cat /sys/class/gpio/gpio50/value"
```

(This switches the amplifier on only. A tone test through MPP AO is still needed.)

## Evidence

```text
—
```

## oetd

- Kind: output command
- `get` value and units: `{ "amp": bool, "volume": 0-100 }`
- `set` values: `amp on|off`, `tone <hz> <ms>`
- Screen tile: speaker icon with a volume meter

## Known limits

- Toggling the amplifier while the codec is not idle may pop. Not measured.
