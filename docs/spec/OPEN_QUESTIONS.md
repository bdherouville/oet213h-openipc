# Open questions

Unknowns, blocked bring-ups (after 3 attempts), and application needs rephrased as generic L2 API
requests. Resolved items are deleted, and their answer moves into the spec.

Format:

```
## <peripheral or topic>: <one-line question>
- Symptom / need:
- Tried (max 3): 1. ... 2. ... 3. ...
- Raw output:
- Next idea / who can answer:
```

## board: which physical unit is the bench device?
- Symptom / need: `/dev/ttyUSB-doorbell` points at `ttyUSB0`, and the doorbell unit is <serial redacted>. Is
  the photobooth unit (<serial redacted>) the same hardware revision?
- Next idea / who can answer: the user.

## network: Linux uses a random MAC on every boot
- Symptom / need: a DHCP reservation needs a stable MAC. U-Boot uses the factory `ethaddr` but
  Linux does not receive it. The DTB is appended to the uImage, so U-Boot cannot fix it up, and
  the kernel command line is built in.
- Raw output (2026-10-24, image oet213h-ram-cleanup):
  ```
  uboot # printenv ethaddr ipaddr serverip
  ethaddr=48:ea:63:xx:xx:bb
  ipaddr=192.168.0.4
  hisi-femac 10010000.ethernet: using random MAC address fa:11:38:39:e8:2c
  2: eth0: <BROADCAST,MULTICAST> mtu 1500 qdisc noop qlen 1000
  ```
- Found: the U-Boot env sits at 0x80000 on `mmcblk0` (CRC, then `key=value\0` pairs). With the
  factory MAC set by hand, the DHCP reservation answers:
  ```
  udhcpc: lease of 192.168.0.4 obtained from 192.168.0.254, lease time 604800
  ```
- Fix committed in `contrib/oet213h/ram-admission-init.sh` (d4feab69), **not yet booted**. Close this
  item once a cold boot prints `OET_NET mac=48:ea:63:xx:xx:bb` and gets 192.168.0.4.

## Inventory unknowns (2026-10-24)

Each heading is `oetd id: question`. Evidence: `evidence/2026-10-24-inventory.md`. Every next probe
below that drives a line or sends a byte needs the user's OK first (inventory was read-only).

## backlight: is GPIO67 the backlight enable, and is it PWM-dimmable?
- Known: stock table `ctr_lcd_backlight` GPIO67 out-high; stock ioctl `DEV_LCD_BACKLIGHT_CTL`.
- Next: export GPIO67 as input and read its level while the panel is lit (read-only).

## rfid: does the card-reader MCU answer on ttyAMA1 at 19200, and what is its frame format?
- Known: stock writes `card_reader_app.bin` to UART4 at 19200; native UART4 is `ttyAMA1` (driver default 9600).
- Next: `stty -F /dev/ttyAMA1 19200 raw; cat` while presenting a card (passive listen).

## status-led: which UART frames set the LED colour?
- Known (stock RE run s535/s536, not re-verified): `FF F1 01 01 F3` red, `FF F1 01 02 F4` green.
- Next: after `rfid` is confirmed, send one frame with the user's OK.

## buzzer: is the buzzer driven by the card-reader MCU or by a GPIO?
- Known: stock `DRV_SetCardReaderWiegandBuzzer`; no buzzer GPIO in the QPTSV2R2B09 table.
- Next: decompile `DRV_SetCardReaderWiegandBuzzer` in stock `libdriver.so` (REA).

## ir-rx: is an IR receiver populated?
- Known: DT node `hi_ir` 0x120f0000 only; stock ships `hi3516cv500_ir.ko`.
- Next: load the IR module from RAM and press a remote, or check the PCB.

## button-open: what level does GPIO38 read when the exit button is pressed?
- Next: export GPIO38 as input, read idle and pressed.

## button-alarm: what level does GPIO64 read when pressed, and is it the physical pushbutton near the 5-pin connector?
- Next: export GPIO64 as input, read idle and pressed.

## door-contact: what level does GPIO29 read with the contact open and closed?
- Next: export GPIO29 as input; bridge the door-contact terminal.

## alarm-in: what levels do GPIO4 and GPIO5 read, and which terminals are they?
- Next: export as inputs and read; trace the connector.

## lock: which terminal does GPIO3 switch, and is 1 "unlocked"?
- Known: stock initialises it out-low; two relay-like parts on the board photo.
- Next: with the user's OK, drive GPIO3 high briefly and listen for the relay click.

## alarm-out: which terminal does GPIO6 switch?
- Next: same procedure as `lock`, on GPIO6.

## wiegand: is the Wiegand port wired out on this unit, and which kernel driver replaces kwiegand.ko?
- Known: stock GPIOs 47/46 in, 65/68 out; `/dev/wiegand%lu` from kwiegand.ko.
- Next: decide between a GPIO-bitbang driver and userspace edge timing.

## rs485: which UART carries RS-485?
- Known: DE = GPIO48; stock opens `/dev/ttyAMA2`, `/dev/ttyAMA3` and `/dev/ttyAMA4`; the DT has uart@120a1000 and uart@120a2000 disabled.
- Next: decompile `Rs485GetTxEnPin` and its caller in `libdriver.so` (REA).

## ble: is a BLE module fitted, and on which bus?
- Known: GPIO26 reset, GPIO27 status, GPIO28 mode.
- Next: read GPIO27 as input; search `libdriver.so` and the `program` tree for the BLE UART.

## mcu: which physical UART do the security (NU76) and temperature modules use on this product?
- Known: stock writes both to `/dev/ttyAMA1`, relinked to `ttyHI0` (hi_uart.ko), at 9600/115200; reset GPIO39.
- Next: REA on `hi_uart.ko` for its base address.

## wifi: is a Wi-Fi dongle fitted but unpowered?
- Known: no USB device besides the Cypress hub; `wifi_pwr_en` GPIO18 is not driven by the native image.
- Next: with the user's OK, drive GPIO18 high and re-run `lsusb`.

## temp: does the CV500 tsensor work under this kernel?
- Next: find the tsensor registers in the SDK; read them with `devmem` (read-only).

## camera2: is there a second sensor or a gyro?
- Known: an earlier RE run got an I/O error at 0x30 on I²C1; the DT `/media/gyro` node has no address.
- Next: probe again with the media modules loaded (sensor clock on).
