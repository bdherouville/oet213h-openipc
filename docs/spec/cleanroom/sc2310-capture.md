# SC2310 capture: frame timing, AE/AWB contract — clean-room functional specification

Companion to `sc2310-init.md`, which covers the init sequence, the register encodings of
exposure and gain, and the VTS formula. This document does not repeat those tables; it refers
to them as "init §n".

Sources analysed (read-only, REA with the Ghidra 12.1.4 provider), all from the OET-213H stock
firmware:

| Binary | sha256 |
| --- | --- |
| SC2310 sensor library | `a0a76af33cc755ecdbf225fffe88c8d8d5556e5f7eca7e9879a557462c0ea664` |
| Stock `sys_config.ko` | `5317a50f0d7a6a8672111b48c8ad3447370eb4212923050d197f9bd8c9650974` |
| Stock image library (`libimg.so`) | `1ad095c3ae1977a23592ce4708e45f5ae3e9967fba395e54a1bdf6c75ccb5af9` |

This document holds facts and rules only. "Inferred" marks a conclusion drawn from the facts,
not read directly. UNKNOWN means none of the binaries establishes it. Where a field name of
the HiSilicon SDK sensor-callback structures is used, the mapping from the observed offset to
the field comes from the public SDK headers' layout, not from the binary; such mappings are
marked inferred when the offset alone does not make them certain.

## Evidence index

| ID | Evidence ID | Binary, address | What it observed |
| --- | --- | --- | --- |
| C1 | ev_940f2d236b20054c03d7b8cb4b2b1b2e962ae94a8d53e4858b3e1824f76b9d74 | sys_config, 0x1035c | sensor name to clock-selector value |
| C2 | ev_7600408a34a0bf122768a9aa408237739fae6c4dbfa89e850c9c9b460df03966 | sys_config, 0x10f1c | where the selector is written |
| C3 | ev_d3f32887e0b4c430175a2be5dd734af3eef8dba17f4bc779de474f22f5fe5a26 | sys_config, 0x110dc | register-block base addresses mapped |
| C4 | ev_b1d61eefbebdc49fe57cba13b7067a4b86994aa177375486b5997d2c87234dc8 | sys_config, 0x11594 | the only SC2310 name string ("sc2310") |
| C5 | ev_d403356650d7f1ed49465e3663f6d70ec43bbb25028f8edaebe17118f576ceac | sensor lib, 0x14694 | AE defaults reported to the AE |
| C6 | ev_a75bc9a059569cb309afd846fc0622fb077b7791f029153f87267127fadf8af3 | sensor lib, 0x13ca8 | frame-rate set: VTS and the AE timing fields |
| C7 | ev_3d5831ee2056af6979917a8d1880ba19e7277fac08f08dacc12d839549cf541b | sensor lib, 0x155ec | slow-frame-rate (VTS extension) callback |
| C8 | ev_48e5b036b5ea41e5c47d67d84868973271d077133db2d2c0883f55acba1a960c | sensor lib, 0x149c0 | register-update table: delays, update flags |
| C9 | ev_a3d59704e8b9c14523488a24cea8a65318ef8a74a7f119a266ae64f90a53515e | sensor lib, 0x15060 | AWB defaults reported to the AWB |
| C10 | ev_d7108e8edf8e4706450803f28b3992ae2f5493d4df2d68df9700da2538d56af8 | sensor lib, 0x34028 | AWB saturation table and CCM table bytes |
| C11 | ev_3f0d3a68482d1b9bdf3e8b2fe58dbcc3c702a7a0d543b300cc50487ee639c184 | sensor lib, 0x156b8 | black level |
| C12 | ev_57f8539a4d2ca9d2c840d0f9a86282316663a3f4e27dd554fd1fdf263e410df2 | sensor lib, 0x154f4 | table-mode analog-gain lookup |
| C13 | ev_deebce579b78c9e41d0e8e0623702697ba2ce7ac04d72bee7e04eb34a8702066 | sensor lib, — | symbol inventory (which tables are initialised data, which are zeroed) |
| C14 | ev_0688f8389de267a9b0ffdcae031322c0d4abcd93b5b5175b53d7c67353c978cd | libimg, 0x2f8d8 | stock AE registration: per-sensor exposure-range table chosen |
| C15 | ev_c8e37162ba32cd2ff339722589a3abf6335759fbdaa407b07c4193f16e621b2d | libimg, 0x78818 (ELF symbol value 0x68818) | the SC2310 exposure-range table bytes |

Earlier evidence E4, E5, E6, E8, E13, E17, E18 is in `sc2310-init.md`.

## 1. Frame timing

### 1.1 Input clock the stock sys_config gives the SC2310

| Item | Value | Evidence |
| --- | --- | --- |
| Register | CRG block base 0x1201_0000, offset 0xF0, i.e. **0x1201_00F0** | C3, C2 |
| Field for sensor 0 | bits [5:2] (4 bits); sensor n uses bits starting at 6n + 2 | C2 |
| Write rule | read-modify-write of that 4-bit field only; done only when the sensor is not a parallel (CMOS) sensor | C2 |
| Value for the name "sc2310" | **0xA** (same value for "sc2232" and "sc4210") | C1 |
| Value for the IMX sensors (imx290, imx327, imx307, imx335, ...) | 0x8 | C1 |
| Value for "NULL" or an unknown name | 0 (an unknown name also prints "is not supported") | C1 |
| Names the stock module knows for this sensor | only "sc2310", matched exactly (no mode, bit depth or clock suffix) | C1, C4 |

Meaning of the selector values (from the public Hi3516CV500 documentation, not from the binary;
consistent with the IMX sensors getting 0x8, since they run from 37.125 MHz):

| Selector | Sensor clock |
| --- | --- |
| 0x0 | 74.25 MHz |
| 0x1 | 72 MHz |
| 0x2 | 54 MHz |
| 0x3 | 50 MHz |
| 0x4 to 0x7 | 24 MHz |
| 0x8 | 37.125 MHz |
| 0x9 | 36 MHz |
| **0xA** | **27 MHz** |
| 0xB | 25 MHz |
| 0xC to 0xF | 12 MHz |

**Stock: the SC2310 gets 27 MHz, selector 0xA in bits [5:2] of 0x1201_00F0.** (C1, C2; MHz
meaning from SoC documentation.)

For comparison (repository fact, not vendor binary): the open sys_config this project builds
maps `sc2310_linear_1080p25_raw12_27m` to the same selector 0xA (see
`tools/firmware/prepare_s543_media.py`). So on paper the stock and the open setup feed the
sensor the same clock.

### 1.2 What the sensor library assumes

The library contains **no input-clock parameter at all**: one PLL setting per mode (init §1), no
24/27 MHz branch, no MCLK constant (C13, init E1/E15). The only timing knowledge it carries is a
fixed line rate per mode, expressed as the constant in the VTS rule (C6, init §3):

| Mode | Constant (lines per second, inferred meaning) | VTS at 30 fps |
| --- | --- | --- |
| Linear 1080p 12-bit (image modes 1 and 2; our mode) | 33 780 | 1126 |
| Linear 1080p 10-bit (image modes 3 and 4) | 67 560 | — (1126 at 60 fps) |
| WDR 2-to-1 | 67 500 | — |

Rules (C6):

- fps = 33 780 / VTS for the 12-bit linear mode; VTS = integer part of 33 780 / fps.
- The library reports to the AE a line period of integer part of (1 000 000 / (fps × VTS)),
  i.e. 29 for every frame rate (in microseconds, inferred; the true value is 29.60 µs).
- It reports "lines per 500 ms" = integer part of (fps × VTS / 2), i.e. 16 890 at 30 fps and
  16 887 at 25 fps with VTS 1351.

Since 33 780 is fixed and the stock clock is 27 MHz (§1.1), **the library's line rate is the line
rate at 27 MHz** (inferred: the stock pairs this library with that clock and nothing else).

### 1.3 Pixel clock and line time per input clock (inferred)

The PLL registers in the sequence (0x36E9 and 0x36F9, init §2) carry no meaning in any of the
binaries, so the PLL multiplier is UNKNOWN. What follows assumes the PLL ratio is fixed by the
sequence, so the line rate scales linearly with the input clock.

HTS register 0x320C/0x320D = 1100 (init §3). SmartSens HTS units are UNKNOWN from the binaries;
both readings are given.

| Input clock | Line rate | Line time | Pixel clock if HTS counts 1 clock | Pixel clock if HTS counts 2 clocks | fps at VTS 1351 | VTS for 25 fps |
| --- | --- | --- | --- | --- | --- | --- |
| 27 MHz (stock) | 33 780 lines/s | 29.60 µs | 37.16 MHz | 74.32 MHz | 25.004 | **1351 (0x0547)** |
| 24 MHz | 30 027 lines/s | 33.30 µs | 33.03 MHz | 66.06 MHz | 22.23 | 1201 (0x04B1) |
| 25 MHz (selector 0xB, for reference) | 31 278 lines/s | 31.97 µs | 34.41 MHz | 68.81 MHz | 23.15 | 1251 (0x04E3) |

Exactly 25.000 fps is not reachable with an integer VTS at 27 MHz; 1351 (25.004 fps) is the
value the library itself uses (init §3), 1352 gives 24.985 fps.

### 1.4 Is 23.33 fps at VTS 0x0547 a clock mismatch? (inferred)

- 23.33 fps at VTS 1351 means a real line rate of about 31 520 lines/s, 93.3 % of the library's
  33 780. Equivalently, at 33 780 lines/s it means a real frame of about 1448 lines
  (1448 gives 23.329 fps).
- A 24 MHz feed would give 22.23 fps, not 23.33. **24 MHz does not explain it.**
- A 25 MHz feed (selector 0xB) would give 23.15 fps, 0.8 % from the measurement. That fits only
  if the measurement is coarse (23.33 is exactly 70 frames in 3 s). Selector 0xB is one step
  from 0xA, so a wrong field value or position would show up exactly like this.
- The open sys_config writes the same 0xA as stock (§1.1), so if the CRG field really reads back
  0xA, the clock is not the cause.

Checks that separate the candidates, in order (inferred):

1. Read back 0x1201_00F0 and extract bits [5:2]. Expected 0xA. 0xB means 25 MHz; 0x4..0x7 means
   24 MHz.
2. Read back sensor registers 0x320E/0x320F. Expected 0x05/0x47. If the sensor still holds its
   power-on VTS, the frame length is the sensor default (UNKNOWN from the binaries; a default of
   1448 would produce exactly 23.33 fps). init §2.1 notes the sequence itself never writes VTS.
3. Check the programmed integration time. The library never lets it exceed 2 × VTS − 6
   half-lines (§2.1). An integration value above that makes a SmartSens sensor stretch the frame
   (inferred, sensor behaviour not in the binaries); about 2890 half-lines would stretch the
   frame to about 1448 lines.
4. Measure fps over a longer window (at least 10 s) to tell 23.15 from 23.33.

If checks 1 to 3 are all as expected, the real line rate at 27 MHz is about 31 520 lines/s and
the library's 33 780 is wrong for this sensor; the VTS for 25 fps would then be about 1261
(0x04ED). Treat that as a calibration value to be measured, not a fact.

## 2. AE integration contract

The stock application does **not** use the HiSilicon AE algorithm: its own AE (source file name
`img_ae_uv.c`) calls the sensor library's AE-default callback and then applies its own
per-sensor exposure-range table (C14). Both are given here.

### 2.1 Integration time

| Item | Value | Evidence |
| --- | --- | --- |
| Registers | 0x3E00 (value bits 15:12 in its low nibble), 0x3E01 (bits 11:4), 0x3E02 (bits 3:0 in its upper nibble) | init §4.1 |
| Unit | half-lines (inferred: maximum is about twice VTS) | C5, C6 |
| Minimum | 3 | C5 |
| Maximum | **2 × VTS − 6**, recomputed on every frame-rate change and every slow-frame-rate request | C5, C6, C7 |
| Maximum at VTS 1126 / 1351 / 0x7FFF | 2246 / 2696 / 65 528 | C5, C6, C7 |
| Target range the AE may use | 1 to 0xFFFF | C5 |
| Register clamp | 0xFFFF | init §4.1 |
| Accuracy declared | linear, step 1.0, offset 0 | C5 |

In lines: the maximum is VTS − 3 lines.

### 2.2 Analog gain

| Item | Value | Evidence |
| --- | --- | --- |
| Registers, encoding | 0x3E08 coarse, 0x3E09 fine; band table in init §4.2 | init §4.2 |
| Unit the library takes | 1/64 (0x40 = 1x) | C5 |
| Minimum / maximum | 0x40 (1x) / 0x0ACC = 2764 (43.19x) | C5 |
| Target min / max | same as min / max | C5 |
| Accuracy declared | linear, step 1/64 | C5 |
| In 1024 = 1x units | 1024 to 44 224 | derived from C5 |

The library also carries a 231-entry gain table and a table-mode lookup (C12), but declares
linear accuracy, so the AE does not use the table in this mode (init §4.4).

### 2.3 Sensor digital gain

| Item | Value | Evidence |
| --- | --- | --- |
| Registers, encoding | 0x3E06 coarse, 0x3E07 fine; table in init §4.3 | init §4.3 |
| Unit | 1/128 (0x80 = 1x) | C5 |
| Minimum / maximum | 0x80 (1x) / 0x0FF0 = 4080 (31.875x) | C5 |
| Accuracy declared | linear, step 1/128 | C5 |
| In 1024 = 1x units | 1024 to 32 640 | derived from C5 |

### 2.4 ISP digital gain

| Item | Value | Evidence |
| --- | --- | --- |
| Unit | 1/256 (shift 8; 0x100 = 1x) | C5 |
| Target min / max | 0x100 (1x) / 0x200 (2x) | C5 |

### 2.5 Total gain and the split

| Stage | Range |
| --- | --- |
| Analog | 1x to 43.19x |
| Sensor digital | 1x to 31.875x |
| ISP digital | 1x to 2x |
| Analog × sensor digital | 1x to about 1377x |
| All three | 1x to about 2753x |

The library contains **no split routine** for linear mode. Its gain callback receives an
already-split analog value and digital value and only encodes them (init §4.2, §4.3). The split
is the AE algorithm's job. The rule an implementation should follow, which is the SDK AE
convention (inferred, not in these binaries): fill analog gain first up to its maximum, then
sensor digital gain, then ISP digital gain; within each stage use the stage's own step.

The stock application's own AE range table for this sensor (C15) is eight 32-bit values; the
field meanings below are inferred from the values and the pattern of maximum/minimum pairs:

| Position | Value | Inferred meaning |
| --- | --- | --- |
| 1 | 39 939 | maximum exposure time, µs (about one 25 fps frame) |
| 2 | 51 | minimum exposure time, µs |
| 3 | 45 056 | maximum analog gain, 1024 = 1x (44x) |
| 4 | 1024 | minimum analog gain (1x) |
| 5 | 32 768 | maximum sensor digital gain (32x) |
| 6 | 1024 | minimum sensor digital gain |
| 7 | 8192 | maximum ISP digital gain (8x) |
| 8 | 1024 | minimum ISP digital gain |

So the stock AE allows up to 8x ISP digital gain, beyond the library's 2x. Which of the two
limits wins in the stock pipeline is UNKNOWN.

### 2.6 Update latency and latching

| Item | Value | Evidence |
| --- | --- | --- |
| Bus | I2C, device 0x60 (8-bit), 2 address bytes, 1 data byte | C8 |
| Registers in the per-frame table (linear) | 9: 0x3E00, 0x3E01, 0x3E02, 0x3E06, 0x3E07, 0x3E08, 0x3E09, 0x320E, 0x320F | C8 |
| Per-register write delay | 0 frames for all nine | C8 |
| "Config to valid" delay the library declares | **2 frames** | C8 |
| Update flags | all nine are flagged for writing on every frame, not only on change | C8 |
| Group hold / latch register | **none**: no group-hold register appears in the table, the sequence, or any runtime write | C8, init §4.4 |

Rules (inferred from the declared values): write exposure, gain and VTS in the same frame,
all at once; expect the new values to take effect two frames later; when computing AE
feedback, pair a statistics frame with the settings written two frames earlier.

### 2.7 AE defaults the library reports (linear mode)

Field names follow the SDK AE-default structure; the offset-to-field mapping is inferred where
marked.

| Field | Value | Evidence |
| --- | --- | --- |
| Histogram thresholds | 0x0D, 0x28, 0x60, 0x80 | C5 |
| AE compensation | 0x38 (56) | C5 |
| Lines per 500 ms | VTS × 30 / 2 = 16 890 at the default VTS, or a value the application set; on frame-rate change fps × VTS / 2 | C5, C6 |
| Flicker frequency | 0x3200 = 50 Hz (8.8 fixed point) | C5 |
| Line period | 29 (µs) | C5, C6 |
| Initial exposure | 76 151 (0x12977), unless the application set one | C5 |
| Full lines standard | the current VTS (1126 by default, 1351 after setting 25 fps) | C5, C6 |
| Full lines maximum | 0x7FFF | C5 |
| Integration time | see §2.1 | C5 |
| Analog / digital / ISP gain | see §2.2 to §2.4 | C5 |
| AE route / extended route | empty (zero entries); extended route not valid | C5 |
| Iris F-number max / min | 10 / 0 (inferred: F1.0 / F32) | C5 |
| Exposure strategy | 0 (inferred: highlight priority) | C5 |
| Initial AE speed, tolerance | not set by the library | C5 |

Anti-flicker on/off and its mode are not set by the library; only the 50 Hz frequency is
(C5). Whether the stock AE enables anti-flicker is UNKNOWN.

## 3. AWB, colour and black level

### 3.1 AWB defaults (C9)

| Field | Value |
| --- | --- |
| Reference colour temperature | 4950 K (0x1356) |
| Static white-balance gains at the reference (R, Gr, Gb, B; 256 = 1x) | 463, 256, 256, 438 (R 1.809x, B 1.711x) |
| Calibration curve parameters P1 to P6 | −111, 367, 0, 210 601, 128, −159 498 |
| Golden R / B gain | 0 / 0 (no golden-sample calibration) |
| Sample R / B gain | whatever the application set; 0 by default (C13: zero-initialised) |
| Initial WB gains (R, G, B) | whatever the application set; 0 by default (C13) |

The curve parameters are consumed by the SDK AWB algorithm; how it turns them into a
colour-temperature curve is not in these binaries (UNKNOWN). With fixed AWB, the static gains
above are the library's white point at 4950 K.

### 3.2 AWB saturation by gain (C10)

Valid. 16 saturation values, one per gain step (step size UNKNOWN; the SDK convention is
one per doubling of total gain, inferred):

| Step | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11–16 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Saturation | 128 | 124 | 118 | 110 | 110 | 108 | 102 | 80 | 72 | 64 | 56 |

### 3.3 Colour correction matrices (C10)

Four valid entries (the table has seven slots; the last three are identity). Coefficients are
in 256 = 1.0 units, row-major, rows are output R, G, B; each row sums to 256. Stored as
sign-magnitude 16-bit values (bit 15 = negative; inferred from the row sums).

| Colour temperature | Row R | Row G | Row B |
| --- | --- | --- | --- |
| 6420 K | 520, −232, −32 | −90, 463, −117 | −9, −134, 399 |
| 4850 K | 510, −212, −42 | −101, 474, −117 | 3, −154, 407 |
| 3630 K | 435, −151, −28 | −163, 494, −75 | 6, −272, 522 |
| 2525 K | 535, −275, −4 | −92, 400, −52 | −10, −217, 483 |
| (2100, 1600, 1400 K: unused slots) | identity | identity | identity |

For fixed AWB at the 4950 K static gains, the 4850 K matrix is the nearest entry (inferred).

### 3.4 Black level (C11, init §5)

0xF0 (240) on all four Bayer channels, 12-bit scale; fixed, not updated with gain. White level
0x0FFF (init §5).

## 4. Slow shutter and long exposure

| Rule | Evidence |
| --- | --- |
| Only the AE's slow-frame-rate request extends the frame; it passes a frame length in lines | C7 |
| The library clamps it to at most 0x7FFF, stores it as the current VTS and writes it through 0x320E/0x320F in the per-frame table | C7, C8 |
| The integration-time maximum becomes 2 × new VTS − 6 half-lines | C7 |
| The full-lines-standard value is not changed by this request (it stays at the frame-rate VTS) | C7 |
| Ignored in WDR mode | C7 |
| The integration-time callback never extends VTS on its own; it only clamps at 0xFFFF | init §4.1 |

Longest frame: 32 767 lines, about 0.97 s at 33 780 lines/s; longest integration 65 528
half-lines, the same duration (inferred from the line rate). The full-lines maximum declared to
the AE is the same 0x7FFF (C5). A frame-rate request below 0.119 fps falls back to the default
VTS 1126; exactly 0 fps gives VTS 0x7FFF (init §3).

## UNKNOWN

- The meaning of the PLL registers 0x36E9/0x36F9, hence the true PLL multiplier and the pixel
  clock at any input clock.
- Whether HTS (0x320C/0x320D = 1100) counts one or two pixel clocks.
- The sensor's power-on default VTS.
- Whether an integration value above 2 × VTS − 6 stretches the frame on the SC2310, and by how
  much.
- Whether stock actually achieves 25.00 fps at VTS 1351 (no stock fps measurement).
- Whether anything else in the stock flow writes 0x1201_00F0 bits [5:2] after sys_config
  (only the sys_config write was traced).
- How the SDK AWB algorithm uses curve parameters P1 to P6.
- The gain step per entry of the AWB saturation table.
- Whether the stock pipeline caps ISP digital gain at the library's 2x or libimg's 8x.
- The exact field meanings of the libimg SC2310 exposure-range table (§2.5 is inferred).
- Whether the stock AE enables anti-flicker.
