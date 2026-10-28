# Open questions

Unknowns, blocked bring-ups (after 3 attempts), and application needs rephrased as generic L2 API
requests. Resolved items are deleted, and their answer moves into the spec.

Missing platform elements are GitHub issues (label `missing-element`, CLAUDE.md "Anti-loop rules").
None is open: #1 (PCM), #2 (H.264) and #3 (service binaries) are answered by
[oetd-services.md](oetd-services.md).

Format:

```
## <peripheral or topic>: <one-line question>
- Symptom / need:
- Tried (max 3): 1. ... 2. ... 3. ...
- Raw output:
- Next idea / who can answer:
```

## Inventory unknowns (2026-10-24)

Each heading is `oetd id: question`. Evidence: `evidence/2026-10-24-inventory.md`. Every next probe
below that drives a line or sends a byte needs the user's OK first (inventory was read-only).

## backlight: can it be dimmed?
- Known and inferred: [peripherals/backlight.md](peripherals/backlight.md) (Hardware, Known limits).

## gpio-inputs: exit button, door contact, alarm inputs, tamper
- Set aside by the user on 2026-10-25 ("Mets les entrées GPIO de côté"). Rows stay `unknown`.

## ir-rx: is an IR receiver populated?
- User, 2026-10-25: "je ne crois pas qu'il y ait de recepteur ir ni de ble et wifi" (not checked on the PCB). Deprioritised.
- Known: DT node `hi_ir` 0x120f0000 only; stock ships `hi3516cv500_ir.ko`.
- Next: load the IR module from RAM and press a remote, or check the PCB.

## button-open: what level does GPIO38 read when the exit button is pressed?
- Tried:
  1. 2026-10-25, RAM boot a6a8456d: GPIO38 exported as input, polled every 100 ms for 90 s. It read `0` throughout while the user pressed "the button" 3 times. No change.
  2. Same boot: data registers (offset 0x3FC) of all 12 GPIO banks 0x120D0000–0x120DB000 polled every ~200 ms for 90 s, while the user pressed again and also touched the screen.
     Only bank 2 bit 3 (GPIO19 = touch_int) changed, `0x39 ↔ 0x31`, 18 times. Idle snapshot:
     `0x01 0xFE 0x39 0xDF 0xB0 0xCC 0x38 0x00 0x08 0x00 0xC0 0x00`. Nothing changed for the button.
- So the button the user pressed is on no SoC GPIO in GPIO mode. Either its pad is not muxed to GPIO in our image, or it is another part: a terminal-block
  "exit" input that needs bridging, or a tamper switch read by an MCU. User: "j'ai appuyé sur le bouton de tampering", so both tests above concern the **tamper** switch, not
  the exit button. GPIO38 (exit button) stays untested until the terminal block is wired ("On verra plus tard pour le bornier").

## tamper: where does the tamper switch go? Status: blocked
- Tried (2026-10-25, RAM boot a6a8456d, user pressing the tamper switch):
  1. GPIO38 polled (see button-open): no change.
  2. All 12 GPIO bank data registers polled: only GPIO19 (touch_int) moved.
  3. The reader MCU UART (`/dev/ttyAMA1`, 19200 8N1) captured for 90 s while the user pressed 3 times and then held: `0` bytes.
- Stock: the tamper input is `wgcard_tamp` (a GPIO read by kgpio ioctl 0x2048), and that GPIO is absent on QPTSV2R2B09 (reader-mcu.md R6, R8, R9).
- Remaining candidates: the security MCU (NU76, "mcu" row) on a UART our image does not enable, or a GPIO whose pad is not muxed to GPIO.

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

## rs485: UART1 0x120a1000 is disabled in the native DT
- Known (E#stock-boot): `uart-pl011 120a1000.uart: set rs485 config, gpio[48]`; stock opens `/dev/ttyAMA2`, `/dev/ttyAMA3` and `/dev/ttyAMA4` (inventory, `IOCTL_ERR DEV_RS485_TX_EN`).
- Next: enable `uart@120a1000` in the native DT (L1), then test with an RS-485 adapter; decompile `Rs485GetTxEnPin` and its caller in `libdriver.so` (REA).

## ble: is a BLE module fitted, and on which bus?
- User, 2026-10-25: "je ne crois pas qu'il y ait de recepteur ir ni de ble et wifi" (not checked on the PCB). Deprioritised.
- Known: GPIO26 reset, GPIO27 status, GPIO28 mode.
- Next: read GPIO27 as input; search `libdriver.so` and the `program` tree for the BLE UART.

## mcu: which physical UART do the security (NU76) and temperature modules use on this product?
- Known: stock writes both to `/dev/ttyAMA1`, relinked to `ttyHI0` (hi_uart.ko), at 9600/115200; reset GPIO39.
- Next: REA on `hi_uart.ko` for its base address.

## wifi: is a Wi-Fi dongle fitted but unpowered?
- User, 2026-10-25: "je ne crois pas qu'il y ait de recepteur ir ni de ble et wifi" (not checked on the PCB). Deprioritised.
- Known: no USB device besides the Cypress hub; `wifi_pwr_en` GPIO18 is not driven by the native image.
- Next: with the user's OK, drive GPIO18 high and re-run `lsusb`.

## temp: calibrate the formula against a thermometer
- Formula and its status: [peripherals/temp.md](peripherals/temp.md) (Hardware, Known limits).

## lights: which pad function gives PWM?
- Known: [peripherals/lights.md](peripherals/lights.md) (pinmux, PWM rows). Do not touch pad 0x111F002C ([cleanroom/sdk-cv500.md](cleanroom/sdk-cv500.md)).
- Next (attempt 3 of the PWM hypothesis): the user covers the light sensor so the LEDs are on, while PWM toggles between 0 % and 100 %. If the brightness changes, PWM only dims
  LEDs that the light sensor gates. If not, look for an enable GPIO, or for the stock `DEV_LIGHT_DUTY_CTL` path.

## camera2: why does the SC2232 (sensor 2) not answer on I2C1? Status: blocked, parked by the user 2026-10-25
- Symptom: `oet-probe camera2` → `sensor_id_read rc=0xffffffff`, `hibvt-i2c 120b1000.i2c: wait idle abort!, RIS: 0xc10`; `i2cdetect -y -r 1` finds no address (`wait rx no empty timeout, RIS: 0x610`). Only the SC2310 answers, on bus 0 at 0x30.
- Known: dual-sensor hardware (manuinfo HardVer `SEN-0302C290`), sensor board `02C290 A1`, main board `02C2S4 A0` ([evidence/2026-10-25-camera-board.jpg](evidence/2026-10-25-camera-board.jpg)). Spec: [cleanroom/sensor2.md](cleanroom/sensor2.md) (SC2232, I2C1 at 0x30, sensor clock CRG+0xF0 bits 11:8 = 0xA).
- Stock never starts it (E#stock-boot): `Manuparse:OET-213H-WH DoubleSnsType is FALSE SensorNum 1`, `sensor0: sc2310`, `sensor1: NULL`; I2C1 is not in the stock pin-mux list.
- Tried (2026-10-25, one line per hypothesis):
  1. Pads, clock, reset and MIPI as in sensor2.md §8 (0x114F007C/80/60/64/6C/70, CRG 0x869→0xA69, bit 7 of 0x12090000), retries at 100 and 300 ms, read-only scan of 0x08–0x77 on I2C1: no ACK; with an internal pull-up on SCL as well: `wait idle abort!, RIS: 0x611`, still no ACK (SCL has no external pull-up).
  2. Another bus: pads 0x111F0018/1C = 0x501, read-only scan of buses 0–2: bus 0 only the SC2310, bus 1 idle timeout, bus 2 `wait idle abort, RIS 0x611`, nothing ACKs.
  3. Power: the user measured U3 and U6 = 2.8 V (AVDD for each sensor), U4 and U5 = 3.3 V while `camera2` looped, so the AVDD hypothesis is closed. Candidate enables GPIO90, GPIO15 and GPIO86 driven high one at a time (pad mux not checked): no change.
- Next (user): (a) open the unit and check whether a second sensor module is fitted and connected; or (b) boot the stock firmware and read `/proc/driver/productname` (expect qptsv2r2b09) and `/proc/driver/sensortype` (expect sc2310). If a module is fitted: measure DOVDD 1.8 V (not measured), MCLK and reset on the U3 side, and the I2C1 lines at the FPC.
- The newer stock firmware QPTS-B2209.6.13 has an encrypted `uimage.bin` and `program.bin`, so it cannot be read without reversing the update decryption.

## L2 requests from the app UIs (2026-10-26, from docs/spec/ui/)

These are app needs found in the UI inventory ([ui/components-from-apps.md](ui/components-from-apps.md))
that are not screen components. Each is to become a generic oetd API.

## camera: a frame or still for apps
- Symptom / need:
  - the doorbell shows its own 480×270 RGB1555 preview, read from a frame file written by an external
    camera provider (`OETPV001` header; components-from-apps D4);
  - the photobooth captures stills and video.

  With oetd owning the camera, apps need `get camera frame` (a scaled still on request) or a
  shared-memory ring.
- Done for JPEG: `stream jpeg [quality]` (issue #4, [oetd-services.md](oetd-services.md) §3b). Open: a
  scaled RGB1555 frame for the doorbell preview.

## oetd: SIGTERM with the camera running panicked the kernel
- Symptom: 2026-10-28, `kill -TERM` of the installed oetd (photobooth app running, camera streaming):
  `Internal error: Oops: 5` in interrupt context, `PC is at gdc_get_node_from_free_list [open_gdc]`,
  `Kernel panic - not syncing: Fatal exception in interrupt`. With `set camera stream off` first, then
  SIGTERM, it was clean twice.
- Next idea: find what differs between the shutdown path (main.rs watcher) and `set camera stream off`.

## camera: auto-exposure point from a touch
- Symptom / need: the legacy photobooth UI set the AE metering point from a press anywhere on the
  preview (components-from-apps P21). The generic form would be `set camera ae_point <x> <y>`.
- Next idea / who can answer: check the vendor ISP API for a metering window (`HI_MPI_ISP_SetExposureAttr`
  weights).

## oetd: app's `ui page` refused once after boot ("no page … in the current layout")
- Symptom: 2026-10-28, build 313c3eb851da, once right after boot: the photobooth app's first `ui page format`
  was refused while the current layout was still the app's splash `ui.conf` (no pages). In main.rs the boot
  layout is shown before `apps::boot`, and `apps::start` shows the app's `ui.conf` before it spawns the app;
  no other path replaces the layout.
- Tried: the app now logs every `ui preview` reply and `ui get`'s source when a `ui page` fails. Reboot test on
  581c5b0d5819: `ui preview home: {"ok":true}`, then `ui page format` worked. Not reproduced.
- Next idea: if it comes back, the app's log gives `ui get`'s source at the failure.

## touch: GT911 interrupt (GPIO19 = GPIO2_3) drops reports (#10)
- Symptom: 2026-10-28, a RAM-boot kernel with `&gpio_chip2 { interrupt-controller; #interrupt-cells = <2>; };`
  and `touchscreen@5d { interrupt-parent = <&gpio_chip2>; interrupts = <3 2>; }` in ram-boot.dtsi: goodix
  binds the IRQ (`84: … pl061 3 Edge gt911`, no `poll` attribute; pl061 GPIO2 `40c=0x08` IS=0 edge,
  `410=0x08` IEV=1 rising: goodix takes the trigger from the GT911 config, which says rising; the line idles
  low). The user drew several strokes for ~20 s: `/proc/interrupts` went 0 → 210 only, and the ink store got
  one stroke of 37 points with jumps up to 350 px: most reports, and the finger-up ones, are lost. Polled mode
  (17 ms) has none of this.
- Tried: 1 of 3 (this binding). The patch is kept out of the tree (it was ram-boot.dtsi only).
- Next idea: a level trigger instead of an edge (pl061 supports level; goodix 4.9 takes the type from the
  GT911 config, so either patch goodix to keep the DT type or check the INT pulse width with a scope).
