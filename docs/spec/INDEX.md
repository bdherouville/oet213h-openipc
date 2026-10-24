# Peripheral index

The only place that holds peripheral status. Status values and sourcing rules:
`.claude/skills/oet-spec/SKILL.md`. Rows marked *candidate* still need to be confirmed as
present on this board.

| Peripheral | Kind | Bus / addr / GPIO | Linux interface | Driver | Status | oetd id |
| --- | --- | --- | --- | --- | --- | --- |
| Display (600×1024 LVDS, portrait) | out | — | `/dev/fb1` ARGB1555 | `oet_fb` (br-ext-oet213h/imported/kernel/oet_fb.c) | detected | `display` |
| Touch (GT911) | in | I²C — / — | `/dev/input/event?` | — | detected | `touch` |
| Camera (SC2310) | in | I²C (attic camera-i2c0 dts) / MIPI | MPP VI/VPSS | `oet_isp_i2c`, oet-s543-isp/media | detected | `camera` |
| Ethernet | in/out | `10010000.ethernet`, PHY addr 0, 100M | `eth0` (down at boot) | `hisi-femac` | detected | `network` |
| eMMC | in/out | SDIO — | `/dev/mmcblk0`, p1 `oet-data` @ 759693312 | — | detected | `storage` |
| USB host / mass storage | in | — | `/dev/sd*` | — | unknown | `usb` |
| Speaker | out | amp enable GPIO50, active high | MPP AO | — | unknown | `speaker` |
| Microphone | in | — | MPP AI | — | unknown | `mic` |
| RFID reader *(candidate)* | in | — | — | — | unknown | `rfid` |
| Lights / LEDs *(candidate)* | out | — | — | — | unknown | `lights` |
| Buttons *(candidate)* | in | — | — | — | unknown | `buttons` |
| Wi-Fi *(candidate)* | in/out | — | — | — | unknown | `wifi` |
| RTC *(candidate)* | in | — | — | — | unknown | `rtc` |
| Watchdog | — | SoC | `/dev/watchdog` | — | unknown | `watchdog` |
| SoC temperature | in | SoC | — | — | unknown | `temp` |

Sources for the pre-filled cells: `br-ext-oet213h/README.md` (display, touch, camera are
hardware-verified), DTS file names in `br-ext-oet213h/attic/board/uniview/oet213h/`, and
`br-ext-oet213h/imported/reference/package/oet-hwd/speaker_gpio.h` (GPIO50). The doorbell work reached the device over SSH,
which is why Ethernet is marked `detected`.
