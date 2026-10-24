# Second video sensor (SC2232) — clean-room functional specification

Sources analysed (read-only, stock OET-213H firmware):

| Artifact | sha256 |
| --- | --- |
| `lib/libsns_sc2310_sc2232.so` (dual-sensor library) | `e3e50cf2809bcfa6ee38b39036b41e2a3165ce85666d6f174221c1792ef087ae` |
| `sys_config.ko` | `5317a50f0d7a6a8672111b48c8ad3447370eb4212923050d197f9bd8c9650974` |
| `kmanuparse.ko` (product / sensor identification) | `7b613faefefbfdcaf0ad5a3a07873fc528c912751ba67a560cd95d21fe07d5a7` |
| `lib/libdriver.so` (MIPI attributes, lane maps) | `a04356b55120d92da9b39385bab3fcb2258bcc9afaae7b60a6f3650d7e55a37c` |
| `bin/init.sh`, `load3516dv300` | plain-text scripts |

Analysed with REA (Ghidra 12.1.4 provider). Facts carry an evidence ID and an address. "L" IDs
are byte-level reads of the same files done locally (ELF symbol, relocation and data dumps,
objdump call-argument extraction) because the shared REA server was being switched between
targets by concurrent sessions; each L item is stated with the file and virtual address it came
from. REA addresses for the `.so` files are the ELF virtual address plus 0x10000; for the `.ko`
files they are Ghidra's relocated addresses. "Inferred" marks a conclusion drawn from facts;
UNKNOWN means the artifacts do not establish it. Sensor 0 (SC2310) is specified in
`sc2310-init.md`; this file adds only what differs or concerns sensor 2.

## Evidence index

| ID | Evidence ID | Address | What it observed |
| --- | --- | --- | --- |
| K1 | ev_eabc7b4f5762a5dee0a55bd21d0b3d8ef519f7897182ef4c3129cf7846e50589 | kmanuparse 0x11638 | double-sensor decision from the build-info string |
| K2 | ev_0848df9825effb1fa7c6c8b405c5aa9b8a580482506800e5146dfb7560953012 | kmanuparse 0x10d80 | single / multi sensor type and lane-mode tables |
| K3 | ev_84eb37dc6ca12cb0b70671df69329fff1dc511af18b597ce5b69b16e2c259e8f | kmanuparse 0x122ac | `/proc/driver/sensortype` format (names joined by "-") |
| L1 | local dump | kmanuparse `.rodata` symbols gastDoubleSnsBDTab, gastSensorBDTab, gastSensorNameTab, gastMultiSensorBDTab | table contents (section 1) |
| I1 | text | init.sh lines 376-409; load3516dv300 line 66 | sensor selection and `sys_config` arguments |
| S1 | ev_d3f32887e0b4c430175a2be5dd734af3eef8dba17f4bc779de474f22f5fe5a26 | sys_config init_module | register bases and call order |
| S2 | ev_8f27ce1501f3607982fbae102b2c43b20373d4092adbd2cbb113a1cf4c5d4779 | sys_config clkcfg | CRG writes for the hi3516cv500 chip |
| S3 | ev_fb88007a211ffff3065ebecc03d3caddbd658e3152292146c742e4760471329b | sys_config 0x10f1c | per-sensor clock field and bus pinmux |
| S4 | ev_2c15189085b3a16fd627abc4d0632ce8108b5b309205ce633c9fe0ec7de2ca06 | sys_config 0x1035c | clock code per sensor name |
| S5 | ev_c8e672f4a4fd2c6f5e6ddb3f9892c9d30c2dc1e05a367b6a8a886327b22d5781 | sys_config 0x10e08 | I2C / SPI pinmux per sensor index |
| S6 | ev_171c286ffa4eddd2bb2689cedec88bd5b7876bdee18c05f2968dcd4b4feb6f89 | sys_config 0x10268 | bus type per name (I2C for sc2232) |
| S7 | ev_0d3884271cb3e500edfc5d2289a3248dfe1cbb2f275b2d952632438c645da857, ev_0bf1240f47d54742c252c26b5baed6b24452bfeccd0b9b1969f7fc18e70f7753 | sys_config 0x10cc4 | full pinmux routine; it has no callers |
| S8 | ev_ab6594e1c870b09a03f958385113bc1f31ba333067fdd9222f6cc2c0b1039195, ev_d9af1543487d352b2b50800eb249ed059d10addc8b7a1096ad0e33e0394f9b1d | sys_config 0x108d0 | sensor clock / reset pad mux; it has no callers |
| S9 | ev_2187788821cd5ed8c92cd0b2d3e0a7b1a94d1e4034688fc6fc15a17b0dca984c | sys_config parse_sensor_name | name must follow "snsN=" exactly |
| D1 | ev_66cfd32d8f2e95861948d97b65ac0c15ea55c73426b0ed21ca232d5bf8d51a4d | dual lib 0x1bb14 | init dispatch by ISP pipe number |
| D2 | ev_5572f5c8f31a81839e7e42f652f9e106af273054646b58e442da5a7a2de622f4 | dual lib 0x16420 | SC2232 init: sequence choice, then table flush |
| D3 | ev_8a6d6972361f92a2994be4986a57a0d930a0821665dfa02b7b321c8b8be9ea09 | dual lib 0x14b7c | SC2232 I2C open and slave address |
| D4 | ev_100588a110bd1ec8c869ca9a31b98cdf0f80a331cf73bc54f448aa141ec6e0d3, ev_550f6a93b0a76dcb219126083a0cd624af577944f3841323766af4dc316a9c3a | dual lib 0x48440, 0x48058 | default I2C bus per pipe, SC2232 and SC2310 |
| D5 | ev_9e35292589bab5b466ea15121cc642da3c6c9e5eae36b7e71fbf309a33fa5c6e | dual lib 0x14d10 | SC2232 I2C write framing |
| D6 | ev_396d4940f912842e67ffc30bd193ea92100c0641b8a07810e2cd1c17bb1214dc | dual lib 0x14e30 | SC2232 linear 1080p30 10-bit sequence |
| D7 | ev_0db2a1fe6bee289d488ad08e34e14066a9b82c8c4837383f63737fb16846ecfb | dual lib 0x19650 | SC2232 frame rate to VTS |
| D8 | ev_144de12ff2c405c4a1f17fc88f973691a96782376eb6d72f52b525aba7092064 | dual lib 0x1a2bc | SC2232 gain encoding and logic registers |
| D9 | ev_5ea2c0dbd1d6a36da886c5e0249aad772f89cfd0d2bf392620880cfed652b110 | dual lib 0x1aba8 | SC2232 runtime register table |
| D10 | ev_d84a215cdda6ae4e32da5227d36372a0ef5bdc23ba5b0fa0e8eca34055b6efb3 | dual lib 0x19a90 | SC2232 integration-time encoding |
| D11 | ev_9c7ddf114b1d67d271060d3a0df3d63dc0467669a9936500cf30510e17f8862d | dual lib 0x19340 | SC2232 AE limits |
| D12 | ev_f9ef8b652ae872f7107d711a4603be07dffa5c4dc84f06c516efb91059f0b957 | dual lib 0x1a7d8 | SC2232 ISP defaults (bit depth field, CFA) |
| D13 | ev_3c470792b4aa8f7b19c6abb30c84390c28fe6ba3ddab346ca583ed9b23d03ed0 | dual lib 0x19ed8 | SC2232 image-mode selection |
| D14 | ev_6c8f01fcf683d152cfa776f45a7c6616b826199c638e854cb1d6eb14d4f9c837 | dual lib 0x1b1e8 | SC2232 black level |
| D15 | ev_acb7c99c9fdd2bc74080d084d7a78a1471c93c2479e76207ced53c892db2116a | dual lib 0x1a5e0 | SC2232 AWB defaults (colour calibration) |
| D16 | ev_ae46b2df490da21a7887a70a67e8985c6d89fc23814e3bfe778df985123df548 | dual lib 0x17f94 | SC2310 runtime table in the dual library |
| D17 | ev_50e03fcf8bd95813ea20772f58e62b1d423e29c22659c8f7e82d156d68df2dbf | dual lib 0x16a4c | SC2310 AE limits in the dual library |
| L2 | local objdump | dual lib vaddr 0x2924; single lib vaddr 0x1238 | SC2310 1080p30 sequences compared write by write |
| L3 | local objdump | dual lib vaddr 0x4e30 | SC2232 sequence cross-check (170 writes, no sleep, one console print) |
| R1 | ev_5557ed754af2eeb267b99ec97d4eaf6cc94ee10d5ae4b65acf52bac9d32b6b3c | libdriver 0xd78d4 | lane-id override by lane-mode type and VI device |
| R2 | ev_707a1d45e4461763aa4ffdd2ea60df2e6c8137a86ccc51ff98d5d0254a658eff | libdriver 0xa1c4c | per-device MIPI / sensor clock / reset bring-up order |
| R3 | ev_ee078c65e8d50e5542c1056c37e828fbbe4c9b21d9753589c71c2b35c16837ca | libdriver 0xa913c | MIPI HS (lane-divide) mode, set once |
| R4 | ev_462619f42176571912edf57250d8a5366af0b4d0410b4dfdc86cabf1441b88b7 | libdriver 0xe04fc | dual VI link creation (two VI devices) |
| L4 | local dump | libdriver vaddr 0x1369f8 (MIPI_2lane_CHN0_SENSOR_SC2232_10BIT_2M_NOWDR_ATTR), 0x136d18 (SC2310 12-bit), 0x11084c-0x11086b (lane maps), GOT 0x129200 / 0x129258 | MIPI attribute templates and lane maps |
| K4 | ev_7100e875f8895976f9dd0b0423d6c88bd5f521fca4784d199c84ada0b5c45e7f, ev_542f00ad80007d67ffaacee3b78d2098d5b4bc1878021376b393b72561436301 | kmanuparse init_module 0x12d08 | which string feeds which analysis (product name -> double-sensor count; BUILD_INFO -> sensor types) |
| L5 | local dump | kmanuparse `.rodata` gastProductInfoTab, gastProductNameTab | product type name -> product id -> product profile name |
| G1 | ev_41e519276cadae30a3a90c3366f162ad56c6e18af1a7be7c3d33b0c8193d1d7b | kgpio product_pin_mux 0x1640c | per-product peripheral pin-mux mask, then GPIO mux of the product pin table |
| L6 | local dump | kgpio `.data` gastProductPinTab, gastPeriphPin | product -> pin table and peripheral mask; mask bit -> mux routine |
| G2 | ev_4369f1282a35754986dd02fd84f90820b0b988818b329abc77044c57fb285c89 | kgpio 0x15f64 | kgpio sensor_cfg_mux (the one that runs) |
| G3 | ev_6327280e88909299e2207567dc4ece3c89be9d3bed3e14bed408328512309cd7 | kgpio 0x15f94 | MIPI RX pad mux |
| G4 | ev_fa25a354da55798c7fb405fbfe7d0707f3d36438bd11e1c702876498140acfe9, ev_5b8bfacc22fa546b90804f43b2aabacfd1751458cf437bbf095513cfdcd4449b, ev_a0ad43997fa0535671a5a8b41665a7e4091b408227612f1425c1f71b2d0e1214, ev_1fc57fbea765605b95f84864c7bcb36f1a5b5dcaef1eff2bac5fb7896e546e38 | kgpio 0x15db4, 0x15dd0, 0x15df0, 0x15e0c | I2C0 to I2C3 pad mux |
| H1 | orchestrator report | this unit | HardVer `ENC-0302C2S4;SEN-0302C290;LCD-2304C00J;LENS-4801C09P,4801C09Y`; I2C1 scan with the section 3 settings: no ACK at any address |

## 1. Identity

**Part: SmartSens SC2232**, 1920x1080. The stock firmware names it "sc2232" everywhere
(sys_config, kmanuparse, init.sh, the dual library and libdriver attribute names) (L1, I1, S4,
D6, L4).

How the stock firmware decides the product has two sensors (K1, K2, L1, I1, K3):

1. `kmanuparse.ko` is loaded with two manufacturing strings, the product type name
   (PROTOTYPE_NAME) and BUILD_INFO (K4). The sensor count comes from the **product type name**,
   not from BUILD_INFO: if it contains any of `ET-S51H@`, `D20@`, `D21@` or `ET-S32L@`, the
   count is 2; otherwise 1 (K1, K4). (Corrected; an earlier revision of this file said
   BUILD_INFO.)
2. The sensor type is first looked up in a single-sensor table keyed on board codes in
   BUILD_INFO (`0302C1P9`, `0302C2GL`, `0302C2FT` = sc2310; `3304C04H` = sc2232; `0302C21Q`,
   `0302C212`, `0302C1YU`, `0302C1MW` = sc4210; `0302C_GZ` = GZ_TEST). If none matches, the
   multi-sensor table is used: board code **`0302C290`** gives sensor 0 = type 1 (**sc2310**),
   sensor 1 = type 2 (**sc2232**), lane-mode type **2** for both.
3. `/proc/driver/sensortype` then reads `sc2310-sc2232`. init.sh splits it at "-" into
   SENSOR_TYPE0 = sc2310, SENSOR_TYPE1 = sc2232, passes them to `load3516dv300` as
   `-sensor0 sc2310 -sensor1 sc2232`, which loads `sys_config.ko sensors=sns0=sc2310,sns1=sc2232,`,
   and links `/tmp/libsns.so` to `libsns_sc2310_sc2232.so`.

For this unit see section 8: the board code `SEN-0302C290` is present, but the double-sensor
decision depends on the product type name, which for the QPTSV2R2B09 profile is not a
double-sensor name.

**Chip ID:** the library never reads the chip (its read-register routine is an 8-byte stub and
nothing calls it for identification) (D1, D2). The chip-ID register location and value are
therefore not in the stock code. Inferred: as a SmartSens part it answers at 0x3107 (high) /
0x3108 (low), the same registers that return 0x23 / 0x11 for the SC2310 on I2C0. The expected
SC2232 value is UNKNOWN from the artifacts (publicly reported as 0x2232; unverified).

## 2. Control bus

| Item | Value | Evidence |
| --- | --- | --- |
| Linux I2C bus | `/dev/i2c-1` (default bus number for pipe 2 is 1; pipes 0, 1, 3 have 0xFF = unset) | D3, D4 |
| Controller | hibvt-i2c1 at 0x120B1000 (inferred: the board registers `120b1000.i2c` as i2c-1) | board inventory |
| 7-bit address | **0x30** (I2C_SLAVE_FORCE with 0x30); runtime table uses 0x60 (8-bit form) | D3, D9 |
| Register address width | 2 bytes, high byte first | D5, D9 |
| Data width | 1 byte | D5, D9 |
| Framing | one 3-byte write per register: address high, address low, value | D5 |
| SC2310 (for comparison) | `/dev/i2c-0`, 0x30, same framing | D4, D16 |

The two sensors share the 7-bit address 0x30 and are separated only by bus (inferred).

## 3. Clock, reset, power

### 3.1 sys_config, as loaded for `sns0=sc2310,sns1=sc2232` (S1-S6, S9)

Register bases: CRG 0x12010000, MISC 0x12030000, IOCFG 0x114F0000, IOCFG1 0x111F0000,
IOCFG2 0x112F0000, GPIO 0x120D0000 (S1). Order: clock config, system control, then per-sensor
config (S1).

| Order | Register | Value written | Meaning |
| --- | --- | --- | --- |
| 1 | CRG + 0xF0 (0x120100F0) | 0x00000861 (whole word) | sensor clock/reset word; see bit table below (S2) |
| 2 | sns0 (sc2310): CRG + 0xF0 bits 5:2 | 0xA | sensor-0 clock select code 10 (S3, S4) |
| 3 | sns0 I2C pinmux: IOCFG + 0x74, + 0x78 (0x114F0074, 0x114F0078) | 0x412, 0x412 | I2C0 pads (S5) |
| 4 | sns1 (sc2232): CRG + 0xF0 bits 11:8 | **0xA** | sensor-1 clock select code 10 (S3, S4) |
| 5 | sns1 I2C pinmux: IOCFG + 0x7C, + 0x80 (0x114F007C, 0x114F0080) | **0x412, 0x512** | I2C1 SCL / SDA pads (S5; same values as the standalone I2C1 mux routine) |

The clock field for sensor index N sits at bit (6 x N + 2), 4 bits wide; for sensor 1 that is
bits 11:8 (S3). Resulting CRG + 0xF0 value for this product: **0x00000A69** (computed from
0x861 with both fields set to 0xA).

Bit layout of CRG + 0xF0 (field positions from S3; names inferred from the HiSilicon CV500
PERI_CRG layout, not stated in the binaries):

| Bits | Inferred meaning | Value for this product |
| --- | --- | --- |
| 0 | sensor 0 clock enable | 1 |
| 1 | sensor 0 reset request | 0 |
| 5:2 | sensor 0 clock select | 0xA |
| 6 | sensor 1 clock enable | 1 |
| 7 | sensor 1 reset request | 0 |
| 11:8 | sensor 1 clock select | 0xA |

**Frequency:** code 0xA is used for sc2310, sc2232 and sc4210; code 0x8 for the Sony parts
(S4). The board's sensor-0 name ends `_27m`, so code 0xA = **27 MHz** (inferred; the code to
frequency table is not in the binaries). Both sensors therefore run from 27 MHz MCLK (inferred).

Name matching is exact: the clock code is chosen only when the `snsN=` value is exactly
`sc2232` (or `sc2310`); any other string (including a descriptive mode name or `NULL`) gives
code 0 and prints "not supported" (S4, S9). For sns1 the I2C1 pinmux is written only if the
name is accepted by the bus-type parser (sc2232 is) (S3, S6).

### 3.2 Pads the stock sys_config does not program at load time

The routines that set the sensor clock and reset pads exist but are never called from module
init (S7, S8). Their values, for reference only:

| Register | Value | Inferred meaning |
| --- | --- | --- |
| IOCFG + 0x6C (0x114F006C) | 0x461 | sensor 0 clock pad |
| IOCFG + 0x70 (0x114F0070) | 0x671 | **sensor 1 clock pad** |
| IOCFG + 0x60 (0x114F0060) | 0x452 | sensor reset pad (index UNKNOWN) |
| IOCFG + 0x64 (0x114F0064) | 0x452 | sensor reset pad (index UNKNOWN) |

Superseded by section 8.3: on stock these pads are programmed by `kgpio.ko`, and its reset-pad
values are 0x662 (0x60) and 0x672 (0x64), not 0x452.

### 3.3 Reset sequence (stock libdriver, per VI device) (R2)

The stock application brings each sensor up through the HiSilicon MIPI RX driver, not a GPIO.
The sensor clock/reset index is derived from the VI device number: device 0 -> index 0;
devices 1 and 2 -> **index 1**; device 4 -> 2; device 6 -> 3; any other device "has no sns rst
line". For sensor 2 (VI device 1) the index is 1. Order, per device:

1. enable the MIPI RX clock of the device;
2. reset the MIPI RX device;
3. enable sensor clock, index 1;
4. assert sensor reset, index 1;
5. write the combo-device attribute (section 4);
6. wait **20 ms**;
7. release the MIPI RX device reset;
8. release sensor reset, index 1.

The sensor init sequence (section 5) is written later, by the ISP's sensor-init callback.

No GPIO is named for the second sensor anywhere in the analysed code; reset is the CRG sensor-1
reset bit (inferred to be bit 7 above). Power rails for the sensor: UNKNOWN.

## 4. MIPI

| Item | Value | Evidence |
| --- | --- | --- |
| VI / MIPI RX device | **1** (second of two VI devices; reset index 1) | R2, R4; device number inferred from the two-device link creation |
| ISP pipe used by the stock library for SC2232 | **2** (the library runs the SC2232 path only for pipe 2; any other pipe gets SC2310) | D1, D4 |
| Input mode | MIPI | L4 |
| Data type | **RAW10** (attribute data-type 1; SC2310 12-bit template has 2) | L4; enum meaning inferred |
| WDR | none | L4 |
| Image rectangle | x 0, y 0, 1920 x 1080 | L4 |
| Lane-divide mode | set once for the whole RX to HS mode **1** (2+2) | R3 |
| Lane ids, SC2232 template | **{1, 3, -1, -1}** | L4 |
| Lane ids after stock override | the stock code replaces the template lanes from a per-device map selected by lane-mode type: type 2 (this product) maps device 0 -> {0, 2, -1, -1} and device 1 -> **{0, 1, -1, -1}** | R1, L4, K2 |
| Data rate | UNKNOWN (field 0 in the template) | L4 |

Lane-id conflict: the attribute template for SC2232 says lanes 1 and 3, the stock override for
device 1 says lanes 0 and 1. Which one the stock unit actually streams with is UNKNOWN. Inferred:
with lane-divide 2+2 and sensor 0 on lanes 0 and 2, the free lanes are 1 and 3, so {1, 3} is the
physically consistent choice; {0, 1} may be rejected or remapped by the MIPI RX driver. An
implementer should try {1, 3} first.

Pixel rate (inferred): HTS 2200 x VTS 1125 x 30 fps = 74.25 Mpixel/s; RAW10 on 2 lanes is about
371 Mbit/s per lane.

## 5. Init sequence, default mode

Mode selection (D13, D2): requested size at most 1920 x 1080; linear; frame rate at most 25 ->
image mode 2; above 25 up to 30 -> image mode 1. Both run the **linear 1080p30 10-bit
sequence** below (the library's banner: "SC2232 1080P 30fps 10bit LINE"). Above 30 up to 60 fps
selects the 60 fps sequence (not covered). Image mode 2 is the one for 25 fps.

Framing as in section 2. **No delays**: the sequence calls only the register write and one
console print at the end (L3). The sequence is **170 writes**; write 1 is the software reset,
write 2 standby, write 170 stream on (D6, L3).

| # | Register | Value | Note |
| --- | --- | --- | --- |
| 1 | 0x0103 | 0x01 | software reset |
| 2 | 0x0100 | 0x00 | stream off (standby) |
| 3 | 0x3034 | 0x81 |  |
| 4 | 0x3039 | 0xA2 |  |
| 5 | 0x3624 | 0x08 |  |
| 6 | 0x337F | 0x03 |  |
| 7 | 0x3368 | 0x04 |  |
| 8 | 0x3369 | 0x00 |  |
| 9 | 0x336A | 0x00 |  |
| 10 | 0x336B | 0x00 |  |
| 11 | 0x3367 | 0x08 |  |
| 12 | 0x330E | 0x30 |  |
| 13 | 0x3366 | 0x7C |  |
| 14 | 0x3302 | 0x1F |  |
| 15 | 0x3907 | 0x00 |  |
| 16 | 0x3902 | 0x45 |  |
| 17 | 0x3908 | 0x11 |  |
| 18 | 0x335E | 0x01 |  |
| 19 | 0x335F | 0x03 |  |
| 20 | 0x337C | 0x04 |  |
| 21 | 0x337D | 0x06 |  |
| 22 | 0x33A0 | 0x05 |  |
| 23 | 0x3633 | 0x4F |  |
| 24 | 0x3622 | 0x06 |  |
| 25 | 0x3631 | 0x84 |  |
| 26 | 0x366E | 0x08 |  |
| 27 | 0x3326 | 0x00 |  |
| 28 | 0x3303 | 0x20 |  |
| 29 | 0x3638 | 0x1F |  |
| 30 | 0x3636 | 0x25 |  |
| 31 | 0x3625 | 0x02 |  |
| 32 | 0x331B | 0x83 |  |
| 33 | 0x3333 | 0x30 |  |
| 34 | 0x3635 | 0xA0 |  |
| 35 | 0x363C | 0x05 |  |
| 36 | 0x3038 | 0xFF |  |
| 37 | 0x3639 | 0x09 |  |
| 38 | 0x3621 | 0x28 |  |
| 39 | 0x3211 | 0x0C |  |
| 40 | 0x3320 | 0x01 |  |
| 41 | 0x331E | 0x19 |  |
| 42 | 0x3620 | 0x28 |  |
| 43 | 0x3309 | 0x60 |  |
| 44 | 0x331F | 0x59 |  |
| 45 | 0x3308 | 0x10 |  |
| 46 | 0x3F00 | 0x07 |  |
| 47 | 0x3802 | 0x01 |  |
| 48 | 0x33AA | 0x10 |  |
| 49 | 0x3677 | 0x86 |  |
| 50 | 0x3678 | 0x88 |  |
| 51 | 0x3679 | 0x88 |  |
| 52 | 0x367E | 0x08 |  |
| 53 | 0x367F | 0x28 |  |
| 54 | 0x3670 | 0x0C |  |
| 55 | 0x3690 | 0x33 |  |
| 56 | 0x3691 | 0x11 |  |
| 57 | 0x3692 | 0x43 |  |
| 58 | 0x369C | 0x08 |  |
| 59 | 0x369D | 0x28 |  |
| 60 | 0x360F | 0x01 |  |
| 61 | 0x3671 | 0xC6 |  |
| 62 | 0x3672 | 0x06 |  |
| 63 | 0x3673 | 0x16 |  |
| 64 | 0x367A | 0x28 |  |
| 65 | 0x367B | 0x3F |  |
| 66 | 0x320C | 0x08 | HTS high byte |
| 67 | 0x320D | 0x98 | HTS low byte (HTS = 0x0898 = 2200) |
| 68 | 0x320E | 0x04 | VTS high byte |
| 69 | 0x320F | 0x65 | VTS low byte (VTS = 0x0465 = 1125) |
| 70 | 0x3F04 | 0x04 |  |
| 71 | 0x3F05 | 0x28 |  |
| 72 | 0x3235 | 0x08 |  |
| 73 | 0x3236 | 0xC8 |  |
| 74 | 0x3222 | 0x29 |  |
| 75 | 0x3901 | 0x02 |  |
| 76 | 0x3905 | 0x98 |  |
| 77 | 0x3E1E | 0x34 |  |
| 78 | 0x3900 | 0x19 |  |
| 79 | 0x391D | 0x04 |  |
| 80 | 0x391E | 0x00 |  |
| 81 | 0x3641 | 0x01 |  |
| 82 | 0x3213 | 0x04 |  |
| 83 | 0x3614 | 0x80 |  |
| 84 | 0x363A | 0x9F |  |
| 85 | 0x3630 | 0x9C |  |
| 86 | 0x3306 | 0x48 |  |
| 87 | 0x330B | 0xCD |  |
| 88 | 0x3018 | 0x33 |  |
| 89 | 0x3031 | 0x0A | inferred: output bit depth (0x0A here; the SC2310 12-bit sequence writes 0x0C) |
| 90 | 0x3037 | 0x20 |  |
| 91 | 0x3001 | 0xFE |  |
| 92 | 0x4603 | 0x00 |  |
| 93 | 0x4827 | 0x48 |  |
| 94 | 0x301C | 0x78 |  |
| 95 | 0x4809 | 0x01 |  |
| 96 | 0x3314 | 0x04 |  |
| 97 | 0x303C | 0x0E |  |
| 98 | 0x4837 | 0x35 |  |
| 99 | 0x3933 | 0x0A |  |
| 100 | 0x3934 | 0x10 |  |
| 101 | 0x3940 | 0x60 |  |
| 102 | 0x3942 | 0x02 |  |
| 103 | 0x3943 | 0x1F |  |
| 104 | 0x3960 | 0xBA |  |
| 105 | 0x3961 | 0xAE |  |
| 106 | 0x3966 | 0xBA |  |
| 107 | 0x3980 | 0xA0 |  |
| 108 | 0x3981 | 0x40 |  |
| 109 | 0x3982 | 0x18 |  |
| 110 | 0x3903 | 0x08 |  |
| 111 | 0x3984 | 0x08 |  |
| 112 | 0x3985 | 0x20 |  |
| 113 | 0x3986 | 0x50 |  |
| 114 | 0x3987 | 0xB0 |  |
| 115 | 0x3988 | 0x08 |  |
| 116 | 0x3989 | 0x10 |  |
| 117 | 0x398A | 0x20 |  |
| 118 | 0x398B | 0x30 |  |
| 119 | 0x398C | 0x60 |  |
| 120 | 0x398D | 0x20 |  |
| 121 | 0x398E | 0x10 |  |
| 122 | 0x398F | 0x08 |  |
| 123 | 0x3990 | 0x60 |  |
| 124 | 0x3991 | 0x24 |  |
| 125 | 0x3992 | 0x15 |  |
| 126 | 0x3993 | 0x08 |  |
| 127 | 0x3994 | 0x0A |  |
| 128 | 0x3995 | 0x20 |  |
| 129 | 0x3996 | 0x38 |  |
| 130 | 0x3997 | 0xA0 |  |
| 131 | 0x3998 | 0x08 |  |
| 132 | 0x3999 | 0x10 |  |
| 133 | 0x399A | 0x18 |  |
| 134 | 0x399B | 0x30 |  |
| 135 | 0x399C | 0x30 |  |
| 136 | 0x399D | 0x18 |  |
| 137 | 0x399E | 0x10 |  |
| 138 | 0x399F | 0x08 |  |
| 139 | 0x3637 | 0x55 |  |
| 140 | 0x363B | 0x06 |  |
| 141 | 0x366F | 0x2C |  |
| 142 | 0x5000 | 0x06 |  |
| 143 | 0x5780 | 0x7F |  |
| 144 | 0x5781 | 0x04 |  |
| 145 | 0x5782 | 0x03 |  |
| 146 | 0x5783 | 0x02 |  |
| 147 | 0x5784 | 0x01 |  |
| 148 | 0x5785 | 0x18 |  |
| 149 | 0x5786 | 0x10 |  |
| 150 | 0x5787 | 0x08 |  |
| 151 | 0x5788 | 0x02 |  |
| 152 | 0x57A0 | 0x00 |  |
| 153 | 0x57A1 | 0x71 |  |
| 154 | 0x57A2 | 0x01 |  |
| 155 | 0x57A3 | 0xF1 |  |
| 156 | 0x395E | 0xC0 |  |
| 157 | 0x3962 | 0x89 |  |
| 158 | 0x3E00 | 0x00 | integration time, bits 15:12 |
| 159 | 0x3E01 | 0x8C | integration time, bits 11:4 |
| 160 | 0x3E02 | 0x60 | integration time, bits 3:0 in upper nibble |
| 161 | 0x3E03 | 0x0B |  |
| 162 | 0x3E06 | 0x00 | digital gain coarse (1x) |
| 163 | 0x3E07 | 0x80 | digital gain fine (1x) |
| 164 | 0x3E08 | 0x03 | analog gain coarse (1x) |
| 165 | 0x3E09 | 0x10 | analog gain fine (1x) |
| 166 | 0x3301 | 0x0F | gain-dependent logic register (section 7.3) |
| 167 | 0x3632 | 0x08 | gain-dependent logic register (section 7.3) |
| 168 | 0x3034 | 0x01 |  |
| 169 | 0x3039 | 0x22 |  |
| 170 | 0x0100 | 0x01 | **stream on** |

### 5.1 What follows the sequence

After the sequence the library writes its runtime register table once, in table order, with the
values it holds, if the table has been populated (D2, D9). The SC2232 linear table has
**13 entries** (the SC2310 has 9):

| Order | Register | Delay (frames) | Holds |
| --- | --- | --- | --- |
| 1 | 0x3E00 | 0 | integration time, bits 15:12 |
| 2 | 0x3E01 | 0 | integration time, bits 11:4 |
| 3 | 0x3E02 | 0 | integration time, bits 3:0 in upper nibble |
| 4 | 0x3E06 | 0 | digital gain coarse |
| 5 | 0x3E07 | 0 | digital gain fine |
| 6 | 0x3E08 | 0 | analog gain coarse |
| 7 | 0x3E09 | 0 | analog gain fine |
| 8 | 0x320E | 0 | VTS high byte |
| 9 | 0x320F | 0 | VTS low byte |
| 10 | 0x3812 | 1 | always 0x00 |
| 11 | 0x3301 | 1 | gain-dependent (section 7.3) |
| 12 | 0x3632 | 1 | gain-dependent (section 7.3) |
| 13 | 0x3812 | 1 | always 0x30 |

Entries 10-13 bracket the two logic registers with 0x3812 = 0x00 then 0x3812 = 0x30 (inferred: a
group-hold open / latch pair) and are delayed one frame. In linear mode the library marks entries
10-13 for update on every table query, and entries 1-9 only when their value changed (D9).

### 5.2 Frame timing and stream control

| Item | Register(s) | Value / rule | Evidence |
| --- | --- | --- | --- |
| HTS | 0x320C / 0x320D | 0x0898 (2200), written once in the sequence | D6 |
| VTS in the sequence | 0x320E / 0x320F | 0x0465 (1125) | D6 |
| VTS at runtime (modes 1, 2) | 0x320E / 0x320F | integer part of 33780 / fps, clamped to 0x7FFF; fps above 30 or below 0.119 gives 0x0466; fps exactly 0 gives 0x7FFF | D7, D13 |
| **VTS for 25 fps** | 0x320E = **0x05**, 0x320F = **0x47** | 33780 / 25 = 1351.2 -> 1351 | D7, D13 |
| Integration-time maximum | — | 2 x VTS - 6 (2696 at 25 fps) | D7, D11 |
| Stream on / standby | 0x0100 | 0x01 streams, 0x00 standby (the library's standby and restart callbacks are empty) | D6 |
| Software reset | 0x0103 | 0x01 | D6 |

The frame-rate constant (33780 = 1126 x 30) is the same as the SC2310's and does not match the
1125 the sequence writes; the library uses it unchanged for the SC2232 (D7). The sequence's VTS
is in effect from stream-on until the runtime table writes 0x320E/0x320F; an implementation that
wants 25 fps deterministically writes 0x320E = 0x05, 0x320F = 0x47 itself (inferred).

## 6. Dual-sensor specifics

- **Synchronisation:** none established. Neither library path writes a master/slave or frame-sync
  configuration beyond the fixed sequences, the library has no sync-related strings, and the two
  sensors use independent pipes, buses and table flushes (D1, D2, D6). Whether any fixed sequence
  register configures an external sync is UNKNOWN (no register meanings in the library). Inferred:
  the sensors free-run.
- **IR / mono:** the library treats the SC2232 as a Bayer colour sensor: it returns colour AWB
  defaults with a colour-correction matrix shared with the SC2310 (D15) and the same DNG CFA
  pattern bytes as the SC2310 (RGGB per `sc2310-init.md`) (D12). Whether the fitted module is an
  IR / NIR camera (for example for liveness) is UNKNOWN; libimg carries black-and-white mode
  controls and an IR-cut error string, but nothing ties them to sensor 2.
- **Bit depth:** the sequence is 10-bit and the MIPI template is RAW10 (D6, L4), but the ISP
  default the library reports for image modes 1 and 2 says 12 bits / white level 0x0FFF (D12).
  Inferred: the 12-bit figure is a copy of the SC2310 code; configure the pipe as RAW10. Black
  level: 0x00F0 on all four channels, fixed (D14).
- **Writes to sensor 0 that differ from the single SC2310 library:** none in the register data.
  The dual library's SC2310 1080p30 sequence is identical to the single library's, all 162
  writes in the same order (L2). Its runtime table is the same 9 registers with the same
  framing; the only difference is that on re-query the dual library marks entries for update only
  when their value changed, where the single library marks all of them (D16). Its linear AE
  limits match `sc2310-init.md` (analog 0x40-0x0ACC, step 1/64; digital 0x80-0x0FF0, step 1/128)
  (D17).
- **Pipe dependence:** the library hard-wires pipe 2 to the SC2232 and every other pipe to the
  SC2310 (D1), and the SC2232 default bus is set only for pipe 2 (D4). An implementation reusing
  this split must put sensor 2 on ISP pipe 2 or provide its own mapping (inferred).

## 7. Exposure and gain (SC2232)

### 7.1 Integration time (D10, D11)

Same encoding as the SC2310 linear mode: value clamped to 0xFFFF; 0x3E00 = bits 15:12, 0x3E01 =
bits 11:4, 0x3E02 = bits 3:0 placed in the upper nibble. Limits in linear mode: minimum 3,
maximum 2 x VTS - 6. Default initial exposure handed to the AE: 0x12977 (76151). The sequence's
initial value is 0x3E00/01/02 = 0x00 / 0x8C / 0x60, i.e. 0x08C6 (2246) (D6).

### 7.2 Analog and digital gain (D8, D11)

Analog gain A, unit **1/16** (0x10 = 1x), limits **0x10 to 0xF8** (15.5x). Let n be the number of
significant bits of A. Fine 0x3E09 = the top 5 bits of A (A shifted right by n - 5), so it is
always 0x10-0x1F. Coarse 0x3E08 = 0x03 for A below 0x20; otherwise start from 0x03 and for each
bit of n above 5 shift left by one and set bit 0:

| A range | 0x3E08 | 0x3E09 |
| --- | --- | --- |
| 0x10-0x1F (1x to under 2x) | 0x03 | A |
| 0x20-0x3F (2x to under 4x) | 0x07 | A / 2 |
| 0x40-0x7F (4x to under 8x) | 0x0F | A / 4 |
| 0x80-0xF8 (8x to 15.5x) | 0x1F | A / 8 |

A value of 0 gives coarse 0x03, fine 0x00.

Digital gain D, unit **1/128** (0x80 = 1x), limits **0x80 to 0x0FF0**. Fine 0x3E07 = the top 8
bits of D (D shifted right by n - 8). Coarse 0x3E06 = 0x00 for D below 0x100; otherwise 2 to the
power (n - 8), minus 1:

| D range | 0x3E06 | 0x3E07 |
| --- | --- | --- |
| 0x080-0x0FF | 0x00 | D |
| 0x100-0x1FF | 0x01 | D / 2 |
| 0x200-0x3FF | 0x03 | D / 4 |
| 0x400-0x7FF | 0x07 | D / 8 |
| 0x800-0xFF0 | 0x0F | D / 16 |

A value of 0 gives coarse 0x00, fine 0x00.

### 7.3 Registers written with every gain update (D8, D9)

Chosen from the analog coarse value just computed, and sent through table entries 11 and 12
(one frame late, inside the 0x3812 pair):

| Analog coarse (0x3E08) | 0x3301 | 0x3632 |
| --- | --- | --- |
| 0x03 (below 2x) | 0x0F | 0x08 |
| 0x07 (2x to under 4x) | 0x20 | 0x08 |
| 0x0F (4x to under 8x) | 0x28 | 0x08 |
| 0x1F with fine below 0x1F | 0x80 | 0x08 |
| 0x1F with fine 0x1F (15.5x), or higher | 0x80 | 0x48 |

In addition, every gain update writes **0x5781 = 0x60** and **0x5785 = 0x30** directly to the
sensor, immediately, outside the table (D8). The sequence itself leaves 0x5781 = 0x04 and
0x5785 = 0x18 (D6).

## 8. Bring-up prerequisites

### 8.1 Does the stock firmware ever start sensor 2 on this unit?

On this unit, probably not (inferred from K1, K2, K4, L1, L5, I1, H1):

- kmanuparse derives the **sensor count from the product type name** and the **sensor types from
  BUILD_INFO** (K4). The board code `SEN-0302C290` in this unit's HardVer only selects the type
  pair sc2310 + sc2232 (L1). It does not make the count 2.
- The count is 2 only for product names containing `ET-S51H@` (profile qptsv2r2b10), `D20@`
  (dipcv1r2b51), `D21@` (dipcv1r2b51_1) or `ET-S32L@` (qptsv2r3b02) (K1, L5).
- This unit runs the **QPTSV2R2B09** profile (repository spec, `docs/spec/README.md`). The only
  product names that map to that profile are `ET-B31H-M@`, `ET-B31H-M-WH`, `ET-B31H-WH` and
  `DET-231H-M-WH` (L5). None of them is a double-sensor name.
- With a count of 1, the multi-sensor table yields only sensor 0, so `/proc/driver/sensortype`
  reads `sc2310`. init.sh then passes `-sensor1 NULL`, loads `sys_config sns1=NULL` and links the
  single `libsns_sc2310.so` (K2, K3, I1). The dual library, the sns1 clock field, the I2C1 pad
  mux and VI device 1 are never used.

The unit's actual product type name was not captured, so the chain above is inferred, not
observed. The `/proc/driver/productname` value (expected `qptsv2r2b09`) and
`/proc/driver/sensortype` (expected `sc2310`) on the stock image would settle it. The stock
firmware's behaviour therefore cannot show that a sensor is fitted on the second port of this
unit. The H1 result (no ACK at any address on I2C1) is consistent with no SC2232 being fitted.
It is also consistent with a fitted sensor that is unpowered.

### 8.2 Controller and pads for sensor 2 in the stock dual configuration

When the dual configuration is active, sensor 2 is on **I2C1** (hibvt controller at
0x120B1000, `/dev/i2c-1`). The dual library uses bus 1 for pipe 2 (D3, D4). sys_config muxes the
I2C1 pads for sns1 (S3, S5). No other controller or pad pair is used for sensor 2 anywhere in
the analysed code.

| Pad register | Value | Written by | Function |
| --- | --- | --- | --- |
| 0x114F007C | 0x412 | sys_config, only when sns1 is a valid name (S5); same routine in kgpio (G4) | I2C1 SCL (inferred) |
| 0x114F0080 | 0x512 | as above | I2C1 SDA (inferred) |

kgpio muxes I2C pads by product mask. The mask has no I2C1 bit in any QPTS or DIPC profile
(L6). For QPTSV2R2B09 the mask is 0x5B5E0D, which enables I2C0, I2C2 and I2C3, UART1 to UART4,
SPI1, PWM0 and PWM1, the MIPI RX pads, sensor_cfg and MIPI TX (G1, L6). So on stock, only
sys_config ever puts the 0x7C / 0x80 pads into I2C mode, and only for a dual product. The other
I2C pad pairs belong to other peripherals:

| Controller | Pad registers | Value | Evidence |
| --- | --- | --- | --- |
| I2C0 | 0x114F0074, 0x114F0078 | 0x412, 0x412 | G4 |
| I2C2 | 0x111F0018, 0x111F001C | 0x501, 0x501 | G4 |
| I2C3 | 0x112F008C, 0x112F0090 (plus 0x112F0034 = 0x470) | 0x511 | G4 |

### 8.3 Pad, CRG, GPIO and power writes not already in sections 3 and 4

| Register | Value | Written by | Notes |
| --- | --- | --- | --- |
| 0x114F006C | 0x461 | kgpio sensor_cfg_mux (runs: bit 20 is in the product mask) | sensor 0 clock pad (inferred) |
| 0x114F0070 | 0x671 | kgpio sensor_cfg_mux | sensor 1 clock pad (inferred) |
| 0x114F0060 | **0x662** | kgpio sensor_cfg_mux | reset pad, sensor 0 (inferred) |
| 0x114F0064 | **0x672** | kgpio sensor_cfg_mux | **reset pad, sensor 1** (inferred) |
| 0x114F0018 to 0x114F003C (10 registers) | 0x400 each | kgpio MIPI RX mux (G3) | MIPI RX pads |
| 0x12090000 | bit 7 set (read-modify-write) | kgpio product_pin_mux (G1) | PMC control; meaning UNKNOWN |

The kgpio sensor_cfg_mux is the one stock actually runs. Its reset-pad values (0x662 / 0x672)
differ from the sys_config copy given in section 3.2 (0x452 / 0x452), which is never called (S8,
G2). Use 0x662 and 0x672. Both values select the same low-nibble function (2) as 0x452; they
differ in the drive and pull fields (inferred).

**Which reset pad is sensor 2's:** the routine writes the pads in the order clock 0x6C, clock
0x70, reset 0x60, reset 0x64. By that ordering, 0x64 belongs to sensor 2 and 0x60 to sensor 0
(inferred; no name in the code). Required value 0x672.

**GPIO and power:** the QPTSV2R2B09 GPIO table and the kgpio pin names hold no sensor power,
sensor reset or camera-enable line. The names include power_5v_en, power_12_en, power_12v_en,
id_power_en, wifi_pwr_en, usb hub power, ChipRst, CcmRst and VDRst. None is tied to a sensor in
the analysed code, and the QPTSV2R2B09 table holds none of the sensor-looking ones (L6;
repository GPIO table). No libdriver, sensor-library or sys_config path writes a GPIO or power
enable for sensor 2. Sensor 2 power is therefore UNKNOWN. If the rail is switched, it is either
always on or switched by something outside the analysed files.

Order on stock: kmanuparse, then kgpio (product pad mux, including sensor_cfg and MIPI RX), then
`load3516dv300` / sys_config (CRG clock word and the sns1 I2C1 pads), then libdriver's
per-device MIPI and sensor reset (section 3.3) (I1, G1, S1, R2).

### 8.4 I2C address

The dual library uses only **0x30** for the SC2232: I2C_SLAVE_FORCE 0x30, and 0x60 in the
register table (D3, D9). There is no alternative address, address probe or second address
anywhere in the library.

## UNKNOWN

- This unit's product type name. The double-sensor decision hangs on it, and the profile
  QPTSV2R2B09 implies a single-sensor name.
- Whether an SC2232 is physically fitted on this unit at all (stock never starts one on a
  QPTSV2R2B09 product; I2C1 does not ACK).
- The SC2232 chip-ID value (the stock code never reads it); the register location is inferred.
- The CRG clock-select code to frequency mapping (27 MHz for code 0xA is inferred from the
  SC2310 board name).
- Which reset pad belongs to which sensor (0x64 for sensor 2 is inferred from write order).
- Power rails or any GPIO for sensor 2 (none named).
- The MIPI lane ids the stock unit actually uses for sensor 2: template {1, 3} versus stock
  override {0, 1}.
- MIPI data rate.
- The VI pipe number the stock application allocates for sensor 2 (the library expects 2).
- Whether the two sensors are synchronised in hardware or by any sequence register.
- Whether sensor 2 is an IR / mono module or a colour Bayer module (the library treats it as
  colour).
- Register meanings in the sequence beyond reset, stream, HTS, VTS, exposure, gain and the two
  gain-dependent logic registers.

## 9. Power and enable candidates (from dual-sensor profiles)

Sources for this section, all read locally (no REA):

| ID | Source | What it observed |
| --- | --- | --- |
| P1 | unit 2 `kgpio.ko` (sha256 `427afd5e…a363e`), `.data` symbols `gstGpio<PROFILE>` (1620 bytes, 135 slots of {gpio, flags, name}), decoded with `docs/spec/tools/decode_gpio.py` | every GPIO profile table |
| P2 | unit 1 `kgpio.ko` (sha256 `de66ca27…48511`) | same decode; the QPTSV2R2B09 and QPTSV2R2B10 tables are byte-identical in output to P1 |
| P3 | unit 2 `kgpio.ko` `.data` `gastProductPinTab` (0x38, 304 bytes) and `gastPeriphPin` (0x40e4, 208 bytes) | product id -> peripheral mask; mask bit -> mux routine |
| P4 | unit 2 `kmanuparse.ko` `.rodata` `gastProductInfoTab` (0x2b0), `gastDoubleSnsBDTab` (0x7d0), `gastProductNameTab` (0x8a0) | product name -> product id -> profile; double-sensor names |
| P5 | `config.bin` (sha256 `776c8ce5…703c`): `manuinfo.xml`, `.manuinfolog0`, `flashlog/dmesg.log` | this unit's product name and stock boot log |
| P6 | `config.bin`: `device_cap.xml` (sha256 `9e223b31…720b`), `config_a.xml`, `default_cfg.xml` | video-input and binocular capability |
| P7 | `libdriver.so` symbols `drv_PtsDoubleSnsLinkCreat` (vaddr 0xd175c), `drv_DoubleViLinkCreat` (0xd04fc); objdump call lists | what the dual-sensor paths call |
| P8 | literal scan of `libdriver.so`, `libcommondrv.so`, `libsns_sc2310_sc2232.so` for 32-bit constants in 0x120D0000-0x120DFFFF (GPIO banks) and the pad blocks 0x111F/0x112F/0x114F | raw GPIO or pad addresses in userland |
| P9 | `sys_config.ko` `.modinfo` | module parameters |

Flag meanings in the GPIO tables: 0 = output low, 1 = input, 2 = output high, 0xFFFFFFFF = not
configured (P1). The GPIO number is bank x 8 + bit (GPIOb_n).

### 9.1 This unit's product, and which profiles are dual (P4, P5)

- **Observed:** `manuinfo.xml` and `.manuinfolog0` give `PROTOTYPE_NAME:OET-213H-WH` (an earlier
  factory record on the same partition reads `ET-B31H-M@B`). The stock boot log in
  `flashlog/dmesg.log` prints `Manuparse:OET-213H-WH DoubleSnsType is FALSE SensorNum 1`. This
  resolves the first UNKNOWN above.
- `OET-213H-WH`, `OET-213H-NB-WH`, `ET-B31H-M@`, `ET-B31H-M-WH`, `ET-B31H-WH`, `DET-231H-M-WH`
  and `DET-B31F-M-WH@` all map to product id 11 = `qptsv2r2b09`. None is in
  `gastDoubleSnsBDTab`. (Section 8.1 listed only four of these names; the list here is complete
  for this kmanuparse build.)
- Dual-sensor names (`gastDoubleSnsBDTab`, all with count 2) and their profiles:

| Profile | Product id | Double-sensor names |
| --- | --- | --- |
| QPTSV2R2B10 | 9 | `ET-S51H@`, `OET-515H-WH` |
| DIPCV1R2B51 | 8 | `D20@` |
| DIPCV1R2B51_1 | 10 | `D21@` |
| QPTSV2R3B02 | 13 | `ET-S32L@`, `OET-523L-WH`, `OET-523L-NB-WH`, `QET-5301L-WH@`, `ACS-UAR352L-W-WH` |

Every name that maps to ids 8, 9, 10 and 13 is in the double table, and no name for any other id
is. Dual-ness is therefore a property of the profile (inferred). Single profiles: QPTSV2R2B09,
QPTSV2R3B01_03 (id 12), QPTSV2R3B03 (id 14, no GPIO table of its own in kgpio), QIPCV1R2B31, QIPCV5R6B01,
QIPCV6R3B01, DFDMV1R1B03.

### 9.2 GPIO tables of the dual profiles against QPTSV2R2B09 (P1)

QPTSV2R2B09 (23 entries): alarm_in1 4 (in), alarm_in2 5 (in), alarm_out 6 (low), rs485_en0 48
(low), mcu rst 39 (high), wifi_pwr_en 18 (high), alarm_button 64 (in), door_contact 29 (in),
button_open 38 (in), elec_lock 3 (low), ble reset 26 (high), ble status 27 (in), ble mode 28
(high), wiegand_in1_bit0 47 (in), wiegand_in1_bit1 46 (in), wiegand_out_bit0 65 (high),
wiegand_out_bit1 68 (high), touch_reset 51 (high), touch_int 19 (in), rst_lcd 25 (high),
ctr_lcd_backlight 67 (high), speak_switch 50 (low), usb hub power 87 (high).

GPIOs whose label exists only in a dual profile, or whose number is unused in B09:

| GPIO | Flags | Label | Profile(s) | Same GPIO in B09 |
| --- | --- | --- | --- | --- |
| 90 (GPIO11_2) | high | power_5v_en | QPTSV2R2B10 | unused |
| 90 (GPIO11_2) | high | usb hub power | DIPCV1R2B51, DIPCV1R2B51_1 | unused |
| 89 (GPIO11_1) | high | power_5v_en | QPTSV2R3B02 | unused |
| 3 (GPIO0_3) | high | power_12v_en | QPTSV2R3B02 | **elec_lock** |
| 6 (GPIO0_6) | low | switch_pass2 | QPTSV2R3B02 | **alarm_out** |
| 67 (GPIO8_3) | low / not configured | elec_lock, switch_pass1 | B10, B51, B51_1, R3B02 | **ctr_lcd_backlight** |
| 88 (GPIO11_0) | in / high | wgcard_tamp / usb hub rst | B10, B51, B51_1 / R3B02 | unused |
| 91 (GPIO11_3) | high | wgcard_buzzer_out / 4g reset | B10, B51, B51_1 / R3B02 | unused |
| 24, 25 (GPIO3_0, 3_1) | high | wgcard_error_out, wgcard_ok_out | B10, B51, B51_1 | 25 = **rst_lcd** |
| 8, 10, 11 / 9 | high | run_led_red, active_led, run_led_green / wgcard_buzzer_out | R3B02 | unused |
| 68 (GPIO8_4) | high | rst mcu motorborad | R3B02 | **wiegand_out_bit1** |

**No profile, dual or single, holds a GPIO whose label names a sensor, camera, IR camera,
PWDN, LDO or VDD.** The only power labels anywhere in kgpio are power_5v_en, power_12v_en,
id_power_en, wifi_pwr_en, sd power ctrl, usb hub power and old ENC usb hub power (P1, plus the
kgpio string table). The IR-related labels (IrcutA/B, PIrcut*, Iris*) occur only in the QIPC
profiles and are IR-cut filter and iris drives, not a second camera.

For comparison, the single profile QPTSV2R3B01_03 adds to the B09 layout: power_5v_en 87 (high;
B09 calls the same GPIO "usb hub power"), power_12v_en 89 (low), id_power_en 86 (low), old ENC
usb hub power 15 (high), switch_pass1 3 (low; B09 elec_lock), switch_pass2 6 (low; B09
alarm_out), and run LEDs 8/9/10. DFDMV1R1B03 adds power_5v_en 15 (high).

### 9.3 Per-product code paths for sensor 2 (P3, P7, P8, P9)

- **kgpio:** the only per-product input is the peripheral mask (P3). Bit map: 0 i2c0, 1 i2c1,
  2 i2c2, 3 i2c3, 9-12 uart1-4, 13 spi0, 14 spi1, 16 pwm0, 17 pwm1, 18 i2s0, 19 vi_mipi_rx,
  20 sensor_cfg, 21 bt656, 22 mipi_tx, 23 adc0, 24 adc1. Masks: B09 and R3B01 0x5B5E0D; dual
  B10, B51, B51_1 0x5B4E0D (B09 minus uart4); dual R3B02 and single R3B03 0xDB5E0D (B09 plus adc0).
  **No dual mask sets the I2C1 bit**, and sensor_cfg_mux (bit 20) is the same for all of them.
  kgpio therefore does nothing extra for a second sensor on any product.
- **sys_config:** parameters are `chip`, `sensors`, `g_cmos_yuv_flag`, `g_online_flag` only
  (P9). There is no product input; sensor 2 handling depends only on `sns1` (sections 3, 8.2).
- **libdriver:** `drv_PtsDoubleSnsLinkCreat` and `drv_DoubleViLinkCreat` call only
  System_linkCreate, System_SetViNum, VI/VPSS mode and bind helpers, channel and scale queries,
  memset and logging (P7). No GPIO, ioctl or register write. libdriver's GPIO access goes
  through `/dev/gpioDev` by table slot, and no slot carries a sensor label (P1).
- **Literal scan (P8):** no GPIO-bank or pad-block address appears as a constant in libdriver,
  libcommondrv or the dual sensor library.
- **Result:** no stock code path, for any product, drives a power enable, PWDN or regulator for
  sensor 2. On the dual products sensor 2 power is not software-switched (inferred: it shares
  the sensor board's always-on rail, as sensor 0 does).

### 9.4 Config files (P6)

- `device_cap.xml`, `<ACS>`: `<DoubleEye>0</DoubleEye>`, commented "是否支持红外双目" (supports
  infrared binocular). `<LivenessGrade>0,1,2</LivenessGrade>` is present, so liveness grading is
  offered without a binocular camera (inferred: single-camera liveness).
- `device_cap.xml` `<VinMode>` lists 1080p60/50/30/25 only; `config_a.xml` `<VideoInStream>`
  has `Channel0` only (three streams). No second video input channel exists in the config.
- `config_a.xml` `<FaceLivingAnalysis>` has `Enable 0`. The `Sensor0`/`Sensor1`/`Sensor2`
  blocks in `config_a.xml` are temperature/humidity sensor slots, not video.
- `default_cfg.xml` holds no binocular, IR-camera or second-channel entry.

The config of this unit describes a single-camera device. It does not name a device or channel
for a second camera.

### 9.5 Is the B09 board a dual design?

No (inferred from P1). The four dual profiles share one pinout among themselves: alarm_button
53, door_contact 22, button_open 23, elec_lock 67, BLE 64/65/66, Wiegand in 28/29, Wiegand out
26/27, touch_reset 52, rst_lcd 50, backlight 51. B09 uses a different pinout, and the same
numbers carry other functions there (64 alarm_button, 26-29 BLE and door contact, 67 backlight,
50 speak_switch, 51 touch_reset). B09 matches the single profile QPTSV2R3B01_03 in every entry
except the lock/switch outputs and the power lines, and is close to DFDMV1R1B03. The dual
profiles' extra GPIOs therefore do not transfer to this board by position. Only GPIOs that B09
leaves unused (86, 88, 89, 90, 91, 15) are safe to probe, and their B09 function is UNKNOWN.

### 9.6 Ranked candidates

All candidates are inferred; none is named for a sensor in any artifact. "Safe test" means:
configure the GPIO, then scan I2C1 for 0x30 with the section 3 / 8 settings already applied,
then restore the GPIO to input.

| Rank | Candidate | Value to try | Why | Safe test and risk |
| --- | --- | --- | --- | --- |
| 1 | Not a GPIO: confirm the I2C1 pads electrically | n/a | No stock path for any product switches sensor 2 power (9.3). An idle-low I2C1 means the pull-ups are missing, which on a sensor-board-powered bus means the rail is off or the bus is not routed to I2C1 | Read 0x114F007C / 0x114F0080 back, measure SCL/SDA at the sensor connector with a meter. No risk |
| 2 | GPIO 90 (GPIO11_2) | output high | power_5v_en on QPTSV2R2B10 (the OET-515H dual product); usb hub power on DIPC B51 | Unused in B09, no collision. Risk: unknown load on this board |
| 3 | GPIO 89 (GPIO11_1) | output high | power_5v_en on QPTSV2R3B02 (dual) | Unused in B09. **Risk:** on QPTSV2R3B01_03, the closest relative of B09, GPIO 89 is power_12v_en, default low. High may switch a 12 V output to an external lock or relay. Test with nothing on the 12 V terminals |
| 4 | GPIO 87 (GPIO10_7) | already output high | B09 "usb hub power"; power_5v_en on QPTSV2R3B01_03 | Verify only that it reads high on OpenIPC. Do not drive low (USB hub, and possibly the 5 V rail) |
| 5 | GPIO 15 (GPIO1_7) | output high | power_5v_en on DFDMV1R1B03, old ENC usb hub power on R3B01_03 | Unused in B09, no collision |
| 6 | GPIO 86 (GPIO10_6) | output high | id_power_en on QPTSV2R3B01_03 (ID card reader power) | Unused in B09; low prior for a sensor |
| — | PMC 0x12090000 bit 7 | already set by kgpio | runs for every product (8.3) | Not a sensor-2 lever |

**Do not drive (collision with a B09 function):** GPIO 3 (B09 elec_lock; power_12v_en on
R3B02, switch_pass1 on R3B01_03): driving it high opens the lock. GPIO 6 (B09 alarm_out; relay).
GPIO 67 (B09 backlight; elec_lock on the dual boards). GPIO 64, 65, 68, 46, 47 (B09 alarm_button
and Wiegand). GPIO 26, 27, 28, 29 (B09 BLE and door contact). GPIO 25 (B09 rst_lcd). GPIO 88
and 91 are unused in B09 but are Wiegand-card and reset lines on the dual boards; low priority,
no known collision.

### 9.7 Remaining UNKNOWN

- Whether sensor 2's SCL/SDA reach the I2C1 pads on this board at all, or a different pad pair.
- The B09 function, if any, of GPIOs 15, 86, 88, 89, 90, 91.
- Whether a powered SC2232 is fitted: no stock code on this unit ever powers, clocks or
  addresses it (8.1, 9.1), and its config declares no second camera (9.4).
