# Open questions

Unknowns, blocked bring-ups (after 3 attempts), and application needs rephrased as generic L2 API
requests. Resolved items are deleted, and their answer moves into the spec.

Missing platform elements are GitHub issues (label `missing-element`, CLAUDE.md "Anti-loop rules"):
- [#1](https://github.com/bdherouville/oet213h-openipc/issues/1) PCM audio stream for services (no ALSA on the device);
- [#2](https://github.com/bdherouville/oet213h-openipc/issues/2) H.264 stream from the hardware encoder for go2rtc;
- [#3](https://github.com/bdherouville/oet213h-openipc/issues/3) a place for large service binaries (go2rtc) outside the 16 MB RAM image.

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

## Inventory unknowns (2026-10-24)

Each heading is `oetd id: question`. Evidence: `evidence/2026-10-24-inventory.md`. Every next probe
below that drives a line or sends a byte needs the user's OK first (inventory was read-only).

## backlight: GPIO67 is the on/off enable (answered, see peripherals/backlight.md). Open: can it be dimmed?
- Known: stock ioctl `DEV_LCD_BACKLIGHT_CTL`. Inferred: no PWM channel is free for it, since pwmchip0 has 2 channels and stock uses PWM0/PWM1 for the lights (`PwmLightInit`).

## buzzer: can the SoC make the reader beep? Answer: yes, cmd 0xF3
- `FF F3 01 01 F5` beeps once (~500 ms), heard by the user on 2026-10-25 with nothing connected to the lock/relay outputs. See [peripherals/buzzer.md](peripherals/buzzer.md).
- Still unknown: what data values other than `01` drive (the firmware copies the byte to an output).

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

## rs485: answered by the stock boot log; UART1 0x120a1000 is disabled in the native DT
- Observed (E#stock-boot): `uart-pl011 120a1000.uart: set rs485 config, gpio[48]`.
- Next: enable `uart@120a1000` in the native DT (L1), then test with an RS-485 adapter.

## rs485 (original question): which UART carries RS-485?
- Known: DE = GPIO48; stock opens `/dev/ttyAMA2`, `/dev/ttyAMA3` and `/dev/ttyAMA4`; the DT has uart@120a1000 and uart@120a2000 disabled.
- Next: decompile `Rs485GetTxEnPin` and its caller in `libdriver.so` (REA).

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

## temp: answered, see peripherals/temp.md. Open: calibrate the inferred formula against a thermometer.

## SDK clean-room answers (2026-10-25, docs/spec/cleanroom/sdk-cv500.md); next steps, not yet tested
- lights PWM pad function: not in the SDK (no driver writes 0x111F0024/28). Do not touch 0x111F002C: it is the SVB_PWM pad feeding the core regulator.
- camera rotation in hardware: VI/VPSS 90/270 rotation goes through GDC, which takes its output block from the common VB pools. A rotated 1080×1920 frame
  (stride 1088) needs 3,133,440 B, which is 23,040 B more than our largest YUV pool block. That explains VPSS RecvPic0=0. Next: add a ≥1088×1920×1.5 pool with ≥4 blocks.
- VO/MIPI-TX: loading the MIPI-TX driver with its default `smooth=0` resets the panel link U-Boot set up. Load it with `smooth=1`. VO_Enable skips setup if U-Boot already enabled the device.
- watchdog: not in the SDK; use the kernel SP805 driver.

## lights: answered for on/off. GPIO54/55 with the pads at 0x600 drive them (see peripherals/lights.md). Open: which GPIO is white and which is IR, and which pad function gives PWM?

## lights (original question): do PWM0/PWM1 (0x12070000, pads 0x111f0024/28 = 0x601) drive the illumination LEDs?
- Known: the PWM controller runs. With period 1 ms and duty 50 %, the PWM0 registers read 0x0=0xBB8, 0x4=0x5DC, 0xC=0x5, and PWM1 sits at offset 0x20.
  The user saw the illumination LEDs light up by themselves when covering the light sensor next to U6, under our image, which drives no PWM (see camera2).
- Tried:
  1. 2026-10-25, fresh RAM boot, `/run/lights.sh`: PWM0 and then PWM1 at 100 % for 10 s each, 4 cycles. The user watched and nothing lit.
  2. 2026-10-25, same boot, `oet-probe camera --fixed` (SC2310) in a lit room: off `mean=1376.6`, PWM0 100 % `mean=1373.5`, PWM1 100 % `mean=1380.9`,
     off again `mean=1381.1`. No measurable effect. (An earlier test in other light gave 528 off against 1024 on; see camera2.)
- Stock U-Boot (decompressed from this unit's `boot.bin`, fn ≈0x80803d74 and board_init ≈0x8080348c) sets pads 0x111F0024/28 = 0x600 (GPIO function),
  then drives GPIO54 and GPIO55 high, printing "Turn on the light" and "Turn on the infrared light". So the lights may be plain GPIO54/55, and pad function 1 may not be PWM.
- 2026-10-25, user, booting the stock firmware: "les lumières led s'allument et s'éteignent au boot" (the LEDs switch on, then off, during boot), which fits U-Boot's GPIO54/55 writes.
- Next (attempt 3): the user covers the light sensor so the LEDs are on, while PWM toggles between 0 % and 100 %. If the brightness changes, PWM only dims
  LEDs that the light sensor gates. If not, look for an enable GPIO, or for the stock `DEV_LIGHT_DUTY_CTL` path.

## camera2: why does the SC2232 (sensor 2) not answer on I2C1?
- **Parked by the user, 2026-10-25.** Resume with the measurement below.
- Board photos (2026-10-25, user; the sensor board is `evidence/2026-10-25-camera-board.jpg`, EXIF stripped; the others stay uncommitted in `private/`): the sensor board `02C290 A1` (= SEN-0302C290) has one 40-pin FPC,
  `J1`, to the main board `02C2S4 A0` (= ENC-0302C2S4). OSC1 and OSC2 are unpopulated, so the clocks come from the SoC. The regulators U3 (left, "SPFJK")
  and U6 (right) form a symmetric pair, with U4/U5 shared, and all are populated. Next to the FPC on the main board are U10 and a buck regulator (U36, L7 "4R7").
- Next step when resumed: with `camera2` looping, measure U3 and U6 (output and EN) and U4/U5 (output). If one LDO is off with its EN low,
  trace that EN to the FPC pin, then to the main board.
- Known: this unit is the dual-sensor build (manuinfo HardVer `SEN-0302C290`, `LENS-4801C09P,4801C09Y`). Spec:
  [cleanroom/sensor2.md](cleanroom/sensor2.md) gives SC2232, I2C1 at 0x30, sensor clock CRG+0xF0 bits 11:8 = 0xA, and the reset through the MIPI driver.
- Tried:
  1. 2026-10-25: `oet-probe camera2`. Pads 0x114F007C=0x412, 0x80=0x512, 0x60/0x64=0x452; CRG 0x869→0xA69; MIPI HS mode 1, RX1 clock and reset,
     ENABLE_SENSOR_CLOCK(1), RESET/UNRESET_SENSOR(1) → `sensor_id_read rc=0xffffffff`, `hibvt-i2c 120b1000.i2c: wait idle abort!, RIS: 0xc10`.
  2. The same run with retries at 100 and 300 ms, then a read-only scan of 0x08–0x77 on /dev/i2c-1 → no ACK at any address; `wait idle timeout, RIS: 0x10, SR: 0xa0000`.
  3. 2026-10-25, with spec §8 (the pads kgpio actually writes): 0x60=0x662, 0x64=0x672 (sensor 2 reset, inferred), 0x6C=0x461, 0x70=0x671,
     bit 7 of 0x12090000 (0x00100160→0x001001e0), plus the same clock, reset and MIPI steps → again no ACK at any address on I2C1, `wait idle timeout`.
  6. 2026-10-25, the user measured U3 and U6 on the sensor board (`02C290 A1`) while `oet-probe camera2` looped: both carry the same voltages,
     1.1 V, 3.2 V and 5 V on different pins (pin by pin not recorded). The two sides look equally powered, so an unpowered side regulator is unlikely.
     Outputs, same session: U3 and U6 = 2.8 V (AVDD for each sensor), U4 and U5 = 3.3 V. Both sensors are powered, so the power hypothesis is closed.
     User observation, same session: covering the sensor next to U6 with a thumb turns the illumination LEDs on (under our RAM image, which drives no PWM,
     so probably a hardware light sensor). The user places the IR camera on the U3 side. No image appeared on screen, which is expected: our image shows no camera stream.
     Which lens is which, same session, fresh RAM boot, `oet-probe camera --fixed` (SC2310): user covers the video sensor →
     `mean=361.3 min=206 max=1567`; uncovered → `mean=1316.1 min=256 max=4095`. The lens the user covered is the SC2310, so sensor 2 (IR) is the other one, on the U3 side.
     **Dropped by the user, 2026-10-25**: measuring MCLK and reset on the U3 side needs two hands on the probes at once; one camera is enough for now.
     Next hypothesis: sensor 2 stays in reset or gets no MCLK (a sensor in reset or without a clock does not ACK on I2C). Not yet measured: its reset and MCLK, and the I2C1 lines at the FPC.
- Stock DTB and U-Boot analysed (2026-10-25, this unit's eMMC dumps): the appended DTB is the generic HiSilicon demo tree; i2c@120b1000 is `okay` with no children;
  there are no sensor, regulator, pinctrl or gpio-hog nodes. U-Boot never writes 0x114F0060–0x80, CRG+0xF0 or I2C1. Its env has no sensor variable. Nothing new for sensor 2.
  7. 2026-10-25, fresh RAM boot. Before the test the pads read 0x114F007C=0x400 and 0x80=0x500. Setup: sensor 2 clock on and reset released (CRG 0x120100F0=0xA69,
     0x114F0064=0x672), then `i2ctransfer -y 1 w2@0x30 0x31 0x07 r1` (and the same at 0x32):
     - SCL=0x412, SDA=0x512 (as before): `Input/output error`, `wait idle timeout, RIS: 0x10, SR: 0xa0000`.
     - SCL=0x512, SDA=0x512 (internal pull-up on SCL as well): `Input/output error`, `wait idle abort!, RIS: 0x611`, the same signature as the live but empty I2C2.
       Then `i2cdetect -y -r 1`: no address answers (117× `wait rx no empty timeout, RIS: 0x610`). All pads and the CRG were restored afterwards.
     So I2C1's SCL has no external pull-up. With the internal pull-up the bus works, but nothing ACKs. Either I2C1 is not routed to sensor 2,
     or sensor 2's I/O rail (DOVDD, which normally feeds the pull-ups) is off. U3/U6 give only AVDD at 2.8 V; DOVDD 1.8 V was not measured.
- **Status: blocked.** Spec §8 infers that the stock firmware itself never starts sensor 2 on this product. kmanuparse sets the sensor count from the
  product type, and QPTSV2R2B09 maps to single-sensor names, so stock uses `sns1=NULL`. No power rail or GPIO for sensor 2 appears anywhere in stock.
  4. 2026-10-25, new hypothesis "sensor 2 is on another bus": the same setup, plus the I2C2 pads 0x111F0018/1C = 0x501, then a read-only scan of
     buses 0, 1 and 2 → bus 0: only the SC2310 (0x30, 3107=0x23); bus 1: nothing (idle timeout, so likely no pull-ups); bus 2: nothing (`wait idle abort, RIS 0x611`,
     so the bus is alive but nothing ACKs).
  5. 2026-10-25, power-enable candidates from sensor2.md §9, one at a time, each restored afterwards: GPIO90 (was in/0), GPIO15 (was in/1)
     and GPIO86 (was in/1), each set to output high (readback 1), then the full camera2 setup and a scan of buses 0–2 → no change: only the SC2310 on bus 0.
     Caveat: the pad mux of these GPIOs was not checked. If a pad is not in its GPIO function, sysfs does not reach the pin.
     GPIO15 and GPIO86 already read 1 as inputs, which suggests an external pull-up or a line that is already high.
- The user confirms that both cameras are physically wired on the unit (2026-10-25). The datasheet says "Double objectif avec IR et WDR": an IR camera plus a WDR colour camera (SC2310, which works).
  This unit's stock config has DoubleEye=0, so its firmware never uses the IR camera. Hypothesis (user): there is no actionable IR-cut filter, and the system relies on one camera per role.
- Lighting test (2026-10-25, inconclusive): fixed-AE RAW mean 528 with both PWM channels off, against 1024 with PWM0 or PWM1 at 333334/99000 ns.
  The colour frames look the same in all three cases, and the bright spot on the left is present even with both PWM off, so it is not the PWM light. Needs the user to watch the LEDs. The likeliest missing piece is sensor 2's power, which stock never enables.
- The newer stock firmware QPTS-B2209.6.13 (Obsidian file drop) has an encrypted `uimage.bin` as well as an encrypted `program.bin`, so it cannot be read without reversing the update decryption.
- **Observed on stock (2026-10-25, evidence E#stock-boot):** `Manuparse:OET-213H-WH DoubleSnsType is FALSE SensorNum 1`, `sensor0: sc2310`,
  `sensor1: NULL`, and I2C1 is not in the stock pin-mux list (`i2c0`, `i2c2` and `i2c3` only). The stock firmware never uses a second sensor on this unit.
- To unblock (user): (a) open the unit and check whether a second sensor module is actually fitted and connected (the second LENS code may be an IR/light part, not a sensor);
  or (b) boot this unit's stock firmware once and read `/proc/driver/productname` (expect qptsv2r2b09) and `/proc/driver/sensortype` (expect sc2310).
  If a module is fitted, find its power enable on the PCB (the I2C1 lines stay idle-timeout, which fits an unpowered sensor with no pull-ups).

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
- Next idea / who can answer: spec the request once an app moves onto oetd. The size and the format
  (RGB1555, JPEG) depend on the app.

## camera: auto-exposure point from a touch
- Symptom / need: the legacy photobooth UI set the AE metering point from a press anywhere on the
  preview (components-from-apps P21). The generic form would be `set camera ae_point <x> <y>`.
- Next idea / who can answer: check the vendor ISP API for a metering window (`HI_MPI_ISP_SetExposureAttr`
  weights).

## speaker: play an audio file ([#1](https://github.com/bdherouville/oet213h-openipc/issues/1))
- Symptom / need: photobooth video replay plays the clip's audio. oetd only plays tones today.
  The generic form would be `set speaker play <path>` (PCM/WAV).
- Next idea / who can answer: the user, if an app needs it on the device.

## camera: streaming with go2rtc ([#2](https://github.com/bdherouville/oet213h-openipc/issues/2), [#3](https://github.com/bdherouville/oet213h-openipc/issues/3))
- Symptom / need: the user's choice (2026-10-26) for live video to several destinations: the web
  editor, apps, Home Assistant. Today the editor only gets a 1 fps still from `/dev/fb1` (`ui video`).
- Open points:
  - H.264 from the MPP encoder (VENC is not in the oetd video path today);
  - how go2rtc takes it (an RTSP source, or an exec/pipe source);
  - where the go2rtc binary lives: about 10 MB of Go for ARMv7, and the RAM image is 13.9 MB of
    U-Boot's 16 MB limit, so it has to go on oet-data or USB, not in the image;
  - its interaction with oetd's camera ownership.
- Next idea / who can answer: spec it as a separate service, with VENC proven on the board first.

