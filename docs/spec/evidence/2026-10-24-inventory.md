# Peripheral inventory: evidence, 2026-10-24

The INDEX.md rows cite the sections of this file. Two kinds of source appear here:

- **Live board:** a bench unit on the RAM image `oet213h-ram-cleanup`, read through `tools/oet run`.
  It was read only, with one exception: `i2cdetect -y -r` probes by reading a byte at each address.
- **Stock firmware:** copied read-only from the same board's eMMC (`dd | nc`). Each copy's sha256 was
  computed on the board and on the host, and the two match:
  `kernel_bak` at 33 MiB (16 MiB, `a20d2670…`, uImage "Linux-4.9.37", built 2020-04-23) and
  `program` at 116.5 MiB (304 MiB ext4, `a3bab1ca…`). The modules come from the initramfs of
  `kernel_bak`, unpacked with unblob. The binaries were analysed with REA (Ghidra 12.1.4).

The `kernel` partition at 17 MiB no longer holds the stock kernel. Its uImage is named "OET213H OpenIPC",
which means an earlier session wrote over it.

## soc

```
OF: fdt:Machine model: Hisilicon HI3516CV500 DEMO Board
Memory: 236928K/327680K available (5120K kernel code, ... 65536K cma-reserved)
MemTotal:         316800 kB
```

## emmc

```
mmc0: new MMC card at address 0001
mmcblk0: mmc0:0001 004GA0 3.69 GiB
mmcblk0boot0: mmc0:0001 004GA0 partition 1 2.00 MiB
mmcblk0boot1: mmc0:0001 004GA0 partition 2 2.00 MiB
/sys/class/mmc_host: mmc0 -> 10100000.himci.eMMC   mmc1 -> 100f0000.himci.SD
```

The stock partition table comes from `bootargs` in the U-Boot env at 0x80000 on mmcblk0, read with `dd` only:

```
blkdevparts=mmcblk2:1M(boot),16M(bootlogo),16M(kernel),16M(kernel_bak),16M(config),16M(config_bak),
1M(cliinfo),1M(cliinfo_bak),1M(mtd_runtime),32M(calibration),512K(update),304M(program),304M(cache),-(data)
bootcmd=mmc read 0 82000000 8800 8000;bootm 0x82000000
```

## i2c

```
/sys/bus/i2c/devices/3-005d gt911
dmesg -n 1; for b in 0 1 2 5 6 7; do i2cdetect -y -r $b; done   -> no address answers on any bus
i2cdetect -y -r 3 -> bus doesn't support detection commands (oet213h-hibvt-i2c-diagnostic)
```

The SC2310 does not answer on I²C0 in this image. That is expected: the sensor clock and
reset come from the media modules, which this image does not load.

## touch

```
Goodix-TS 3-005d: ID 911, version: 1060
input: Goodix Capacitive TouchScreen as /devices/platform/soc/120b3000.i2c/i2c-3/3-005d/input/input0
```

## display

```
simple-framebuffer 94000040.framebuffer: format=a1r5g5b5, mode=256x153x16, linelength=512
/dev/fb0 only. /media/hifb@11440000 and /media/vo@11440000 are in the DT; their modules are not loaded.
```

stock `program/bin/init.sh` (lines 42 and 334–366): `"GT911_600_1024_7inch"`, with panel profiles `HOLITECH_600_1024_7inch`,
`YIQING_…`, `QIUTIANWEI_…`, `RUIFUHUA_…`. A 7-inch 600×1024 panel; the panel vendor is selected per unit.

## uart

```
120a0000.uart: ttyAMA0 at MMIO 0x120a0000 (irq = 21) is a PL011 rev2      (console)
120a4000.uart: ttyAMA1 at MMIO 0x120a4000 (irq = 22) is a PL011 rev2      (pinctrl reader-pins)
stty -F /dev/ttyAMA1 -> speed 9600 baud (driver default, not configured)
DT: uart@120a1000 disabled, uart@120a2000 disabled
```

stock `init.sh:99`: `isp_nuv -F /program/bin/card_reader_app.bin -U /dev/ttyAMA4 -B 19200 -n card_reader`
(for `MCU_ENC` 0302C28M or 0302C2GK). Stock `/dev/ttyAMA4` is UART4 at `0x120a4000`, which the native kernel names `ttyAMA1`.
stock `init.sh:64,77`: on product `qptsv2r2b09`, `NU76_SECURITY_MODULE.bin` at 9600 and `temp_measure_mod_app.bin`
at 115200 are written to stock `/dev/ttyAMA1`. Lines 436–437 relink that name to `ttyHI0` (hi_uart.ko), so its physical UART is unknown.

## gpio-table

The stock `kgpio.ko` (sha256 `de66ca27…`) exports the symbol `gstGpioQPTSV2R2B09` at `.data+0xe20`, 1608 bytes long
(REA `find_xrefs_to_name`, evidence `ev_1a526cdf…`). Each slot is `{gpio, flags, name*}`, and the names come from the
`R_ARM_ABS32` relocations (`docs/spec/tools/decode_gpio.py`). The flags are `gpio_request_one`
values: 0 means output starting low, 1 input, 2 output starting high. They give the initial state, **not** the active level.

```
  8  gpio   4  = GPIO0_4  flags 1 (in)        alarm_in1
  9  gpio   5  = GPIO0_5  flags 1 (in)        alarm_in2
 10  gpio   6  = GPIO0_6  flags 0 (out-low)   alarm_out
 19  gpio  48  = GPIO6_0  flags 0 (out-low)   rs485_en0
 76  gpio  39  = GPIO4_7  flags 2 (out-high)  mcu rst
 94  gpio  18  = GPIO2_2  flags 2 (out-high)  wifi_pwr_en
100  gpio  64  = GPIO8_0  flags 1 (in)        alarm_button
101  gpio  29  = GPIO3_5  flags 1 (in)        door_contact
102  gpio  38  = GPIO4_6  flags 1 (in)        button_open
103  gpio   3  = GPIO0_3  flags 0 (out-low)   elec_lock
104  gpio  26  = GPIO3_2  flags 2 (out-high)  ble reset
107  gpio  27  = GPIO3_3  flags 1 (in)        ble status
108  gpio  28  = GPIO3_4  flags 2 (out-high)  ble mode
109  gpio  47  = GPIO5_7  flags 1 (in)        wiegand_in1_bit0
110  gpio  46  = GPIO5_6  flags 1 (in)        wiegand_in1_bit1
113  gpio  65  = GPIO8_1  flags 2 (out-high)  wiegand_out_bit0
114  gpio  68  = GPIO8_4  flags 2 (out-high)  wiegand_out_bit1
123  gpio  51  = GPIO6_3  flags 2 (out-high)  touch_reset
124  gpio  19  = GPIO2_3  flags 1 (in)        touch_int
125  gpio  25  = GPIO3_1  flags 2 (out-high)  rst_lcd
126  gpio  67  = GPIO8_3  flags 2 (out-high)  ctr_lcd_backlight
127  gpio  50  = GPIO6_2  flags 0 (out-low)   speak_switch
128  gpio  87  = GPIO10_7 flags 2 (out-high)  usb hub power
```

This decode matches, entry for entry, the table the earlier RE recorded in
`../oet213h-photobooth/from-openipc/oet-photobooth/docs/hardware-map.md:264-288`.
That note gave a different symbol offset and size (0xe38, 1620 bytes), so its copy of `kgpio.ko` was a different build.
On the live board, `gpiochip` 0–88 cover 12 PL061 banks of 8 lines each, at `0x120d0000`–`0x120db000`.

**Second unit** (ethaddr `48:ea:63:xx:xx:aa`, still on stock firmware; the eMMC dump is in
`../stock-firmwares/emmc-48ea63f940f2-20261024/`, hashes in its README). The `kernel` partition there holds a newer stock uImage
"Linux-4.9.37", built 2020-05-15 (sha256 `7e316b11…`, REA `inspect_firmware_regions`, evidence `ev_e4a6b5ec…`). Extracting it with
REA `extract_firmware` (evidence `ev_21862f87…`) gives a `kgpio.ko` with sha256 `427afd5e…`. In that build
`gstGpioQPTSV2R2B09` sits at `.data+0xe38` and is 1620 bytes long, which is the build the earlier RE note described. Decoding it gives
**the same table, entry for entry**: two units and two kernel builds agree. The same module also carries the profiles
QPTSV2R2B10, QPTSV2R3B01_03, QPTSV2R3B02, DIPCV1R2B51, QIPCV1R2B31, QIPCV5R6B01, QIPCV6R3B01 and DFDMV1R1B03.

## pwm

```
/soc/amba/pwm@12070000 | hisilicon,hibvt-pwm | status=okay
/sys/class/pwm/pwmchip0, npwm = 2
ram-boot.dtsi: light-pins = pinctrl@111f0024, pins <0x0 0x1 0x4 0x1> ("the two illumination pads documented in the vendor PWM table")
```

stock `libdriver.so` (sha256 `a04356b5…`, REA `search_strings`, evidence `ev_734dd487…`):
`DEV_LIGHT_DUTY_CTL fail, Num[%lu], Value[%lu]!`, `ulLightPow[%lu] > 1000, change to 1000`,
`drv_GetIRLightCap`, `DEV_LCD_BACKLIGHT_CTL fail:%ld`.

## usb

```
Bus 001 Device 002: ID 04b4:6570        (Cypress hub, 4 ports, on xhci 100e0000)
Bus 001 Device 001: ID 1d6b:0002   Bus 002 Device 001: ID 1d6b:0003
```

stock `init.sh:509-520`: Wi-Fi is loaded according to the USB product ID of a dongle:
`f179` → `8188fu.ko`, `8179` → `8188eu.ko`, `c811` → `rtl8821cu.ko`, anything else → `"There is no WiFi module!!"`.
No dongle is enumerated on this unit.

## network

```
phy_id=0x001cc816, phy_mode=rmii   (Generic PHY on 10011100.mdio:00)
hisi-femac 10010000.ethernet eth0: Link is Up - 100Mbps/Full
```

## rtc-wdt

```
hibvt_rtc 12080000.rtc: rtc core: registered 12080000.rtc as rtc0
/soc/amba/watchdog@12051000 | arm,sp805-wdt | status=okay ; /media/wdg@12050000 | hisilicon,hi_wdg
ls /sys/class/watchdog -> No such file or directory ; stock module: hi3516cv500_wdt.ko
ls /sys/class/thermal  -> No such file or directory
```

## wiegand-rs485

stock `libdriver.so` (evidence `ev_734dd487…`): `/dev/wiegand%lu`, `source/drv_wiegand.c`,
`DRV_GetCardReaderTamperAlarm`, `DRV_SetCardReaderWiegandOk/Err/Buzzer`,
`IOCTL_ERR DEV_RS485_TX_EN fail`, `/dev/ttyAMA2`, `/dev/ttyAMA3`, `/dev/ttyAMA4`.
stock module `kwiegand.ko` is present in `kernel_bak`; it is loaded at `init.sh:198`.

## other-dt

The demo-board DT carries generic spidev placeholders: `spi0.0`, `spi1.0`, `spi1.1` and `spi2.0`, all `rohm,dh2228fv`.
No SPI peripheral is named in the GPIO table, `libdriver.so` or `init.sh`.
`/media/ir@120f0000 hisilicon,hi_ir`; `/media/gyro hisi-gyro-dis`; `/media/adc@120e0000 lsadc disabled`.

## stock-boot

2026-10-25: unit `48:ea:63:xx:xx:aa` boots its own stock firmware (U-Boot autoboot, `kernel` partition, uImage built 2020-05-15).
The console was only listened to, never written. Relevant lines, verbatim:

```
[BootLogo] : LCD Width:600
[BootLogo] : LCD Height:1024
Linux version 4.9.37 (z03221@localhost.localdomain) (gcc version 6.3.0 (HC&C V100R002C00B035_20190218) ) #2 SMP Fri May 15 11:55:47 CST 2020
120a0000.uart: ttyAMA0 at MMIO 0x120a0000 (irq = 23, base_baud = 0) is a PL011 rev2
120a1000.uart: ttyAMA1 at MMIO 0x120a1000 (irq = 24, base_baud = 0) is a PL011 rev2
120a2000.uart: ttyAMA2 at MMIO 0x120a2000 (irq = 25, base_baud = 0) is a PL011 rev2
120a3000.uart: ttyAMA3 at MMIO 0x120a3000 (irq = 26, base_baud = 0) is a PL011 rev2
120a4000.uart: ttyAMA4 at MMIO 0x120a4000 (irq = 27, base_baud = 0) is a PL011 rev2
[ManuparseInfo][Manuparse_AnalysisDoubleSnsType@102]:[    5.412250] Manuparse:OET-213H-WH DoubleSnsType is FALSE SensorNum 1
[ManuparseInfo][Manuparse_AnalysisSensorType@128]:[    5.436899] One Borad Multi Sensor[0] type[1] name[sc2310] laneMode[2]
gpio_info[periph_pin_mux@615]: [    5.578791] i2c0 mux init ok
gpio_info[periph_pin_mux@615]: [    5.585670] i2c2 mux init ok
gpio_info[periph_pin_mux@615]: [    5.592561] i2c3 mux init ok
gpio_info[periph_pin_mux@615]: [    5.599447] uart1 mux init ok
gpio_info[periph_pin_mux@615]: [    5.606407] uart2 mux init ok
gpio_info[periph_pin_mux@615]: [    5.613386] uart3 mux init ok
gpio_info[periph_pin_mux@615]: [    5.620358] uart4 mux init ok
gpio_info[periph_pin_mux@615]: [    5.627319] spi1 mux init ok
gpio_info[periph_pin_mux@615]: [    5.634202] pwm0 mux init ok
gpio_info[periph_pin_mux@615]: [    5.641087] pwm1 mux init ok
gpio_info[periph_pin_mux@615]: [    5.647962] mipi_rx mux init ok
gpio_info[periph_pin_mux@615]: [    5.655107] sensor_cfg mux init ok
gpio_info[periph_pin_mux@615]: [    5.662512] mipi_tx mux init ok
gpio_info[product_pin_mux@651]: [    5.669820] all pin mux success
gpio_info[SetAllLedGpio@666]: [    5.723310] no [gstGreenRunLedGpio] led pin
gpio_info[SetAllLedGpio@667]: [    5.731409] no [gstRedRunLedGpio] led pin
gpio_info[SetAllLedGpio@668]: [    5.739337] no [gstBlueRunLedGpio] led pin
gpio_info[PwmLightInit@142]: [    5.760352] Pwm val min[160] max[435]
==========sensor0: sc2310==========
==========sensor1: NULL==========[    5.892241] Module himedia: init ok
<<-GTP-INFO->> GTP I2C Address: 0x5d
uart-pl011 120a1000.uart: set rs485 config, gpio[48]
f[    8.022702] uart-pl011 120a1000.uart: set rs485 config, gpio[48]
Sensor Type Value > Sensor Total Num, Sensor Value:255, Total:17 [   10.132492] uart-pl011 120a1000.uart: set rs485 config, gpio[48]
===SC2310 1080P 30fps 12bit LINE Init OK!===
........===SC2310 1080P 30fps 12bit LINE Init OK!===
Control set run light to bright failed, slot is 0, status is 1
```
