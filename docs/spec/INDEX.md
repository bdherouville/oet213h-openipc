# Peripheral index

The only place that holds peripheral status. Status values and sourcing rules:
`.claude/skills/oet-spec/SKILL.md`. `E#x` refers to section `x` of
[evidence/2026-10-24-inventory.md](evidence/2026-10-24-inventory.md). GPIO numbers are Linux numbers
(bank × 8 + line). "flag" is the stock `gpio_request_one` initial state, not the active level.

**Port closed on 2026-10-25.** The `enabled` rows make up the supported hardware. A row with any other status is out of scope. Its status records how far it got.

| Peripheral | Kind | Bus / addr / GPIO | Linux interface | Driver | Status | oetd id | Source |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Display, 7" 600×1024 MIPI DSI | out | VO/hifb 0x11440000, MIPI-TX 0x11270000; rst_lcd GPIO25 (flag out-high) | `/dev/fb1` 600×1024 ARGB1555, 2 frames | oet_fb.ko (loaded at boot) | enabled | `display` | measured [peripherals/display.md](peripherals/display.md); vendor-firmware E#gpio-table |
| LCD backlight | out | ctr_lcd_backlight GPIO67, active high (on/off only) | `/sys/class/gpio/gpio67` | gpiolib | enabled | `backlight` | measured [peripherals/backlight.md](peripherals/backlight.md); vendor-firmware E#gpio-table, E#pwm |
| Touch, Goodix GT911 | in | I²C3 0x120b3000 addr 0x5d; touch_int GPIO19 (in), touch_reset GPIO51 (out-high) | `/dev/input/event0` | goodix (IRQ, GPIO2_3) | enabled | `touch` | measured [peripherals/touch.md](peripherals/touch.md), E#touch; vendor-firmware E#gpio-table |
| Camera, SmartSens SC2310 | in | I²C0 0x120b0000 addr 0x30; MIPI RX 0x113a0000 | MPP VI/ISP; `/dev/isp_dev`, `/dev/vi` | open_isp/vi/mipi_rx + oet_isp_i2c (loaded at boot); clean-room SC2310 init | enabled | `camera` | measured [peripherals/camera.md](peripherals/camera.md); spec [cleanroom/sc2310-init.md](cleanroom/sc2310-init.md) |
| Speaker (amp on internal codec) | out | speak_switch GPIO50 (flag out-low, enable = 1); MPP AO dev 0 | `/sys/class/gpio/gpio50` + `/dev/acodec` + MPP AO | open_aio/acodec/ao (loaded at boot) | enabled | `speaker` | measured [peripherals/speaker.md](peripherals/speaker.md); vendor-firmware E#gpio-table |
| Microphone (internal codec) | in | SoC acodec, MPP AI dev 0 | `/dev/acodec` + MPP AI | open_aio/acodec/ai (loaded at boot) | enabled | `mic` | measured [peripherals/mic.md](peripherals/mic.md) |
| Card reader MCU (RFID) | in | UART4 0x120a4000, pinmux 0x111f0000/04 func 0x32; stock 19200 8N1 | `/dev/ttyAMA1` (frames `FF 20 04 UID[4] sum`) | pl011 | enabled | `rfid` | measured [peripherals/rfid.md](peripherals/rfid.md); vendor-firmware init.sh:99 |
| Status LED (under screen) | out | card-reader MCU over UART4: `FF F1 01 01 F3` red, `FF F1 01 02 F4` green | `/dev/ttyAMA1` | pl011 | enabled | `status-led` | measured [peripherals/status-led.md](peripherals/status-led.md) |
| Buzzer | out | card-reader MCU over UART4: `FF F3 01 01 F5` = one ~500 ms beep; also beeps on its own on each card read | `/dev/ttyAMA1` | pl011 | enabled | `buzzer` | measured [peripherals/buzzer.md](peripherals/buzzer.md); spec [cleanroom/reader-mcu.md](cleanroom/reader-mcu.md) |
| Illumination lights (IR + white) | out | GPIO55 white, GPIO54 IR (active high), pads 0x111f0024/28 = 0x600; PWM pad function unknown | `/sys/class/gpio/gpio54`, `gpio55` | gpiolib | enabled | `lights` | measured [peripherals/lights.md](peripherals/lights.md); stock U-Boot |
| IR receiver | in | hi_ir 0x120f0000 | — | hi3516cv500_ir.ko (stock) | unknown | `ir-rx` | measured E#other-dt (DT node only) |
| Tamper switch | in | not on any SoC GPIO in GPIO mode, not on the reader UART | — | — | blocked | `tamper` | measured, see OPEN_QUESTIONS tamper |
| Exit button | in | button_open GPIO38 (in) | `/sys/class/gpio/gpio38` | gpiolib | enabled | `button-open` | vendor-firmware E#gpio-table |
| Alarm button | in | alarm_button GPIO64 (in) | GPIO | — | unknown | `button-alarm` | vendor-firmware E#gpio-table |
| Door contact | in | door_contact GPIO29 (in) | `/sys/class/gpio/gpio29` | gpiolib | enabled | `door-contact` | vendor-firmware E#gpio-table |
| Alarm inputs ×2 | in | alarm_in1 GPIO4, alarm_in2 GPIO5 (in) | GPIO | — | unknown | `alarm-in` | vendor-firmware E#gpio-table |
| Lock relay | out | elec_lock GPIO3 (flag out-low) | `/sys/class/gpio/gpio3` | gpiolib | enabled | `lock` | vendor-firmware E#gpio-table |
| Alarm output | out | alarm_out GPIO6 (flag out-low) | GPIO | — | unknown | `alarm-out` | vendor-firmware E#gpio-table |
| Wiegand in/out | in/out | in GPIO47/46, out GPIO65/68 | stock `/dev/wiegand%lu` | kwiegand.ko (stock only) | unknown | `wiegand` | vendor-firmware E#gpio-table, E#wiegand-rs485 |
| RS-485 | in/out | UART1 0x120a1000 (`uart@120a1000`, disabled in the native DT); DE rs485_en0 GPIO48 | stock `ttyAMA1` | pl011 (DT disabled) | driver-missing | `rs485` | measured on stock E#stock-boot; vendor-firmware E#gpio-table |
| BLE module | in/out | reset GPIO26, mode GPIO28 (out-high), status GPIO27 (in); bus unknown | — | — | unknown | `ble` | vendor-firmware E#gpio-table |
| Aux MCUs (security NU76, temperature) | in/out | mcu rst GPIO39 (out-high); stock UART "ttyAMA1"→ttyHI0 at 9600/115200 | — | — | unknown | `mcu` | vendor-firmware E#gpio-table, init.sh:64,77 E#uart |
| Wi-Fi (USB dongle, optional) | in/out | USB; wifi_pwr_en GPIO18 (flag out-high); RTL8188FTV/8188EUS/8821CU | `wlan0` | 8188fu/8188eu/rtl8821cu (stock) | unknown | `wifi` | measured E#usb (no dongle); vendor-firmware init.sh:509 E#usb |
| Ethernet, PHY id 0x001cc816 | in/out | FEMAC 0x10010000, MDIO 0x10011100 addr 0, RMII 100M | `eth0`, factory MAC from the U-Boot env, DHCP at boot | hisi-femac | enabled | `network` | measured E#network, [peripherals/network.md](peripherals/network.md) |
| USB host + Cypress hub | in | xHCI 0x100e0000 irq 29; hub 04b4:6570 (4 ports); usb hub power GPIO87 | `/dev/sd*` when a stick is plugged; vfat loaded at boot (`oet-start.sh:31`) | xhci-hcd, usb-storage (built in), vfat (module) | enabled | `usb` | measured [peripherals/usb.md](peripherals/usb.md), E#usb; vendor-firmware E#gpio-table |
| eMMC, 004GA0 3.69 GiB | in/out | HIMCI 0x10100000 | `/dev/mmcblk0`, p4 `oet-data` @ 724.5 MiB (ext4, stock data inside; read-only) | himci | enabled | `storage` | measured [peripherals/emmc.md](peripherals/emmc.md), E#emmc |
| SD card slot | in/out | HIMCI 0x100f0000 (mmc1); **connector not fitted** on this unit, out of scope (external storage is USB only) | — | himci | detected | `sd` | measured E#emmc; user 2026-10-25 "le connecteur de carte sd n'est pas soudé" |
| RTC | in | 0x12080000, CR2032 | `/dev/rtc0`, sets the system clock at boot | hibvt_rtc | enabled | `rtc` | measured [peripherals/rtc.md](peripherals/rtc.md), E#rtc-wdt |
| Watchdog | — | SP805 0x12051000 (DT okay), hi_wdg 0x12050000 | none (no `/sys/class/watchdog`) | not bound; stock hi3516cv500_wdt.ko | driver-missing | `watchdog` | measured E#rtc-wdt |
| SoC temperature | in | SoC T-sensor, MISC 0x120300B4 (ctrl) / 0x120300BC (code) | `/dev/mem` (no `/sys/class/thermal`) | none | enabled | `temp` | measured [peripherals/temp.md](peripherals/temp.md); vendor formula (cleanroom/sdk-cv500.md) |
| Second camera, SmartSens SC2232 | in | I²C1 0x120b1000 addr 0x30 (spec, no ACK yet); MIPI RX dev 1, lanes {1,3}; VI dev 1 / pipe 2, RAW10 | MPP VI/ISP | `oet-probe camera2` (no ACK on I2C1) | blocked | `camera2` | spec [cleanroom/sensor2.md](cleanroom/sensor2.md); unit manuinfo `SEN-0302C290` (dual) |
