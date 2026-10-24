# SC2310 sensor init — clean-room functional specification

Source analysed (read-only): the HiSilicon Hi3516CV500 sensor library for the SmartSens SC2310
from the OET-213H stock firmware, sha256
`a0a76af33cc755ecdbf225fffe88c8d8d5556e5f7eca7e9879a557462c0ea664`, analysed with REA (Ghidra
12.1.4 provider). This document contains facts and rules only. Every fact carries the evidence ID
of the REA observation that supports it, and the library address it was observed at. "Inferred"
marks a conclusion drawn from those facts rather than read directly. UNKNOWN means the library
does not establish it.

## Evidence index

| ID | Evidence ID | Address | What it observed |
| --- | --- | --- | --- |
| E1 | ev_78158da03acf91e99770bc0950ced19747fbd4dd417b72c376be5619ba2c7d9e | — | inventory of the library's procedures |
| E2 | ev_a1a8b24fde37d5467a6bd2de8081d03ee3fb023d364c597313a6f209737160f2 | 0x11238 | linear 1080p30 12-bit init sequence |
| E3 | ev_01839127bd5bad3f5648905228eae2c2e09988a9f2f4c302f01ab5f64a51a405 | 0x13380 | sequence selection and post-sequence register flush |
| E4 | ev_a75bc9a059569cb309afd846fc0622fb077b7791f029153f87267127fadf8af3 | 0x13ca8 | frame-rate to VTS computation |
| E5 | ev_af9ee6e976ea3960a2b347fc8ceb6d1ee5310c6a1d668837bd9afc737b26e970 | 0x13858 | gain to register encoding |
| E6 | ev_d189c0de52bb9287db59bbaf95104999109def398fe2b84669aaa82fc423801d | 0x13a24 | integration time to register encoding |
| E7 | ev_48e5b036b5ea41e5c47d67d84868973271d077133db2d2c0883f55acba1a960c | 0x149c0 | runtime register table (addresses, I2C framing, delays) |
| E8 | ev_70e6cd42039fcd6d9711e956cfa4efe60c568c9878a78db16132b330f25d79d1 | 0x14694 | AE limits and defaults |
| E9 | ev_a1af38c10424c06f70b11d0294040c9fbd743cdcf07caf53d2a8deb2233832b0 | 0x134b4 | integration-time maximum (WDR only) |
| E10 | ev_8741a1539a8a1f7ae74a1eb3b0d08042516c2b22bd098cb764866259e6486a37, ev_a2bd01c046e466b159aa0eaa910ba6df4e0a876d59c5389d6bd1e333cd9c369e | 0x154f4, 0x153fc | analog/digital gain table lookups |
| E11 | ev_25242000be1142ddc658da608898fbcc9a9d55fd8c074da644e0c0a90164a715 | 0x15aa8 | AE callback set the library registers |
| E12 | ev_e99d016ef22d635491e7ee76fd2269f3806b0395853e5156f910b031bb6a57e3, ev_f66faa222b8a42714689fa2130354d69204e440cb3f7c917f2163a2fb4d1166c | 0x11118 | I2C write framing; references to the write routine |
| E13 | ev_2062d2ab86bb0e421d18760c14a1e6f104ced26516c2f59f166cb2dfb58997ec | 0x156b8 | black level |
| E14 | ev_c8f04f022aa9fe439e5be44ba808181dbaed8130e7c733642f8ac39b9c003127 | 0x142b0 | image-mode selection from resolution and frame rate |
| E15 | ev_8e7824a2068cd815902a1cb417f94d58b642db14ca37b9acd90ea734f388d3ef | — | string inventory |
| E16 | ev_442b02e2f93e760f15b92d3e3b27c56a6d26656b5d24388462887b678123c353, ev_73c4ada8e947c611f162f31692c6f862a5b89771c2cfd341e10f67e9a0a8fd74 | 0x11238, 0x11224 | callees of the linear sequence; the only sleep call site |
| E17 | ev_917c6991be3f56f3b03350ac60177efc94155bccd981eec11fd47b6ae4a7832f | 0x14c90 | ISP defaults: bit depth, white level, CFA pattern |
| E18 | ev_3d5831ee2056af6979917a8d1880ba19e7277fac08f08dacc12d839549cf541b | 0x155ec | slow-frame-rate (AE-driven VTS) update |

## 1. Init sequences in the library

The library contains exactly three sensor init sequences (E1, E15):

| Sequence | Banner string the library prints (E15) | Used for |
| --- | --- | --- |
| Linear 1080p, 30 fps, 12-bit (at 0x11238) | "1080P 30fps 12bit LINE" | linear mode, frame rate up to 30 fps |
| Linear 1080p, 60 fps, 10-bit (at 0x11c70) | "1080P 60fps 10bit LINE" | linear mode, frame rate above 30 up to 60 fps |
| WDR 2-to-1, 1080p30, 12-bit (at 0x127a8) | "1080P30fps 12bit 2to1 WDR(60fps->30fps)" | 2-to-1 line WDR |

Selection rules (E14, E3):

- The requested size must be at most 1920 wide and at most 1080 high, otherwise the library keeps
  its default (VTS 0x0466) and the 30 fps sequence.
- Linear, requested frame rate at most 25 fps: image mode 2. Above 25 up to 30 fps: image mode 1.
  Both image modes 1 and 2 run the **linear 1080p30 12-bit sequence**.
- Linear, above 30 up to 50 fps: image mode 4; above 50 up to 60 fps: image mode 3. Both run the
  linear 1080p60 10-bit sequence. Above 60 fps is rejected.
- WDR 2-to-1 runs the WDR sequence (only for image modes 1 and 2).

**Applicable to this board (linear, 1080p, 25 fps, RAW12):** image mode 2, the linear 1080p30
12-bit sequence, followed by a VTS of 1351 for 25 fps (section 3). (E14, E3)

**24 MHz versus 27 MHz:** the library has no MCLK distinction. There is one sequence per mode, no
alternate PLL table, and no string or constant naming an input clock (E1, E15). Which MCLK the
PLL values in the sequence assume is UNKNOWN from this library. The board's sys_config name
(`..._27m`) is the only statement of 27 MHz; the library neither confirms nor contradicts it.

## 2. Linear 1080p30 12-bit sequence (applies to 1080p25)

I2C framing (E12, E7): each write is one 3-byte I2C message: register address high byte, register
address low byte, value. Device address 0x60 in 8-bit form (0x30 7-bit), 2 address bytes, 1 data
byte.

**Delays:** the sequence contains **no delays or sleeps** anywhere. Its only callees are the
register write and a console print after the last write (E16, E2). The library's single sleep
call site (0x11224) is in a different routine, not reached from this sequence (E16).

The sequence is 162 writes, in this exact order (E2). Write 1 is the software reset, write 2 puts
the sensor in standby, and **write 162 (0x0100 = 0x01) starts streaming**. The "Note" column
marks only what the library itself establishes; other registers carry no meaning in the library.

| # | Register | Value | Note |
| --- | --- | --- | --- |
| 1 | 0x0103 | 0x01 | software reset |
| 2 | 0x0100 | 0x00 | stream off (standby) |
| 3 | 0x36E9 | 0xA3 | |
| 4 | 0x36F9 | 0x85 | |
| 5 | 0x337F | 0x03 | |
| 6 | 0x3368 | 0x04 | |
| 7 | 0x3369 | 0x00 | |
| 8 | 0x336A | 0x00 | |
| 9 | 0x336B | 0x00 | |
| 10 | 0x3367 | 0x08 | |
| 11 | 0x3326 | 0x00 | |
| 12 | 0x3631 | 0x88 | |
| 13 | 0x3018 | 0x33 | |
| 14 | 0x3031 | 0x0C | |
| 15 | 0x3001 | 0xFE | |
| 16 | 0x4603 | 0x00 | |
| 17 | 0x4837 | 0x35 | |
| 18 | 0x303F | 0x01 | |
| 19 | 0x3640 | 0x00 | |
| 20 | 0x3636 | 0x65 | |
| 21 | 0x3907 | 0x01 | |
| 22 | 0x3908 | 0x01 | |
| 23 | 0x3320 | 0x01 | |
| 24 | 0x3366 | 0x80 | |
| 25 | 0x57A4 | 0xF0 | |
| 26 | 0x3333 | 0x30 | |
| 27 | 0x331B | 0x83 | |
| 28 | 0x3334 | 0x40 | |
| 29 | 0x320C | 0x04 | HTS high byte |
| 30 | 0x320D | 0x4C | HTS low byte (HTS = 0x044C = 1100) |
| 31 | 0x3302 | 0x10 | |
| 32 | 0x3308 | 0x08 | |
| 33 | 0x3303 | 0x18 | |
| 34 | 0x331E | 0x11 | |
| 35 | 0x3622 | 0xE6 | |
| 36 | 0x3633 | 0x22 | |
| 37 | 0x3630 | 0xC8 | |
| 38 | 0x3301 | 0x10 | |
| 39 | 0x36EB | 0x0B | |
| 40 | 0x36EC | 0x0F | |
| 41 | 0x33AA | 0x00 | |
| 42 | 0x4509 | 0x40 | |
| 43 | 0x391E | 0x00 | |
| 44 | 0x391F | 0xC0 | |
| 45 | 0x3634 | 0x44 | |
| 46 | 0x4500 | 0x59 | |
| 47 | 0x3623 | 0x18 | |
| 48 | 0x3F08 | 0x04 | |
| 49 | 0x3F00 | 0x0D | |
| 50 | 0x3F04 | 0x02 | |
| 51 | 0x3F05 | 0x1E | |
| 52 | 0x336C | 0x42 | |
| 53 | 0x3934 | 0x0A | |
| 54 | 0x3940 | 0x1B | |
| 55 | 0x3941 | 0x40 | |
| 56 | 0x3943 | 0x0E | |
| 57 | 0x3624 | 0x47 | |
| 58 | 0x3621 | 0xAC | |
| 59 | 0x3638 | 0x25 | |
| 60 | 0x3635 | 0x40 | |
| 61 | 0x363B | 0x08 | |
| 62 | 0x363C | 0x05 | |
| 63 | 0x363D | 0x05 | |
| 64 | 0x3324 | 0x02 | |
| 65 | 0x3325 | 0x02 | |
| 66 | 0x333D | 0x08 | |
| 67 | 0x36FA | 0xA8 | |
| 68 | 0x3314 | 0x04 | |
| 69 | 0x3802 | 0x00 | |
| 70 | 0x3E14 | 0xB0 | |
| 71 | 0x3E1E | 0x35 | |
| 72 | 0x3E0E | 0x66 | |
| 73 | 0x6000 | 0x00 | |
| 74 | 0x6002 | 0x00 | |
| 75 | 0x301C | 0x78 | |
| 76 | 0x3037 | 0x42 | |
| 77 | 0x3038 | 0x22 | |
| 78 | 0x3632 | 0x18 | |
| 79 | 0x4809 | 0x01 | |
| 80 | 0x5000 | 0x06 | |
| 81 | 0x5780 | 0x7F | |
| 82 | 0x57A0 | 0x00 | |
| 83 | 0x57A1 | 0x74 | |
| 84 | 0x57A2 | 0x01 | |
| 85 | 0x57A3 | 0xF4 | |
| 86 | 0x5781 | 0x06 | |
| 87 | 0x5782 | 0x04 | |
| 88 | 0x5783 | 0x02 | |
| 89 | 0x5784 | 0x01 | |
| 90 | 0x5785 | 0x16 | |
| 91 | 0x5786 | 0x12 | |
| 92 | 0x5787 | 0x08 | |
| 93 | 0x5788 | 0x02 | |
| 94 | 0x4501 | 0xB4 | |
| 95 | 0x331F | 0x29 | |
| 96 | 0x3309 | 0x30 | |
| 97 | 0x330A | 0x00 | |
| 98 | 0x330B | 0xC8 | |
| 99 | 0x3306 | 0x60 | |
| 100 | 0x330E | 0x28 | |
| 101 | 0x3933 | 0x30 | |
| 102 | 0x3942 | 0x10 | |
| 103 | 0x3364 | 0x1D | |
| 104 | 0x33B6 | 0x07 | |
| 105 | 0x33B7 | 0x07 | |
| 106 | 0x33B8 | 0x10 | |
| 107 | 0x33B9 | 0x10 | |
| 108 | 0x33BA | 0x10 | |
| 109 | 0x33BB | 0x07 | |
| 110 | 0x33BC | 0x07 | |
| 111 | 0x33BD | 0x20 | |
| 112 | 0x33BE | 0x20 | |
| 113 | 0x33BF | 0x20 | |
| 114 | 0x360F | 0x05 | |
| 115 | 0x367A | 0x40 | |
| 116 | 0x367B | 0x40 | |
| 117 | 0x3671 | 0xF6 | |
| 118 | 0x3672 | 0x16 | |
| 119 | 0x3673 | 0x16 | |
| 120 | 0x366E | 0x04 | |
| 121 | 0x3670 | 0x4A | |
| 122 | 0x367C | 0x40 | |
| 123 | 0x367D | 0x58 | |
| 124 | 0x3674 | 0xC8 | |
| 125 | 0x3675 | 0x54 | |
| 126 | 0x3676 | 0x18 | |
| 127 | 0x367E | 0x40 | |
| 128 | 0x367F | 0x58 | |
| 129 | 0x3677 | 0x22 | |
| 130 | 0x3678 | 0x33 | |
| 131 | 0x3679 | 0x44 | |
| 132 | 0x36A0 | 0x58 | |
| 133 | 0x36A1 | 0x78 | |
| 134 | 0x3696 | 0x83 | |
| 135 | 0x3697 | 0x87 | |
| 136 | 0x3698 | 0x9F | |
| 137 | 0x3637 | 0x17 | |
| 138 | 0x3200 | 0x00 | |
| 139 | 0x3201 | 0x00 | |
| 140 | 0x3202 | 0x00 | |
| 141 | 0x3203 | 0x00 | |
| 142 | 0x3204 | 0x07 | |
| 143 | 0x3205 | 0x8B | |
| 144 | 0x3206 | 0x04 | |
| 145 | 0x3207 | 0x3F | |
| 146 | 0x3208 | 0x07 | |
| 147 | 0x3209 | 0x80 | |
| 148 | 0x320A | 0x04 | |
| 149 | 0x320B | 0x38 | |
| 150 | 0x3211 | 0x04 | |
| 151 | 0x3213 | 0x04 | |
| 152 | 0x3E00 | 0x00 | |
| 153 | 0x3E01 | 0x8C | initial integration time, bits 15:12 |
| 154 | 0x3E02 | 0x40 | initial integration time, bits 11:4 |
| 155 | 0x3E03 | 0x0B | initial integration time, bits 3:0 in upper nibble |
| 156 | 0x3E06 | 0x00 | |
| 157 | 0x3E07 | 0x80 | initial digital gain coarse (1x) |
| 158 | 0x3E08 | 0x03 | initial digital gain fine (1x) |
| 159 | 0x3E09 | 0x40 | initial analog gain coarse (1x) |
| 160 | 0x36E9 | 0x23 | initial analog gain fine (1x) |
| 161 | 0x36F9 | 0x05 | |
| 162 | 0x0100 | 0x01 | **stream on** |

### 2.1 What follows the sequence

After the sequence (therefore after stream on), the library writes its runtime register table to
the sensor once, in table order, with the values it currently holds (E3, E7):

| Order | Register | Holds |
| --- | --- | --- |
| 1 | 0x3E00 | integration time, bits 15:12 |
| 2 | 0x3E01 | integration time, bits 11:4 |
| 3 | 0x3E02 | integration time, bits 3:0 (upper nibble) |
| 4 | 0x3E06 | digital gain coarse |
| 5 | 0x3E07 | digital gain fine |
| 6 | 0x3E08 | analog gain coarse |
| 7 | 0x3E09 | analog gain fine |
| 8 | 0x320E | VTS high byte |
| 9 | 0x320F | VTS low byte |

The VTS pair is set by image-mode selection before init: for 25 fps it holds 0x05 / 0x47 (E14,
section 3). This flush happens only if the register table has already been populated; whether
it is populated before the first init in the stock flow is UNKNOWN (it is populated by the ISP's
first register-table query, E7). An implementation that wants 25 fps deterministically must
write 0x320E = 0x05 and 0x320F = 0x47 itself (inferred). The sequence itself never writes
0x320E/0x320F, so the VTS in effect at stream-on until then is the sensor's power-on default,
which is UNKNOWN from the library.

## 3. Frame timing, stream control, reset

| Item | Register(s) | Value / rule | Evidence |
| --- | --- | --- | --- |
| HTS | 0x320C (high), 0x320D (low) | 0x044C (1100), written once in the sequence, never changed at runtime | E2, E7 |
| VTS | 0x320E (high), 0x320F (low) | runtime register; library default 0x0466 (1126) | E4, E7, E14 |
| Stream on / standby | 0x0100 | 0x01 streams, 0x00 standby | E2 |
| Software reset | 0x0103 | 0x01 | E2 |

VTS rule for the linear 12-bit modes (image modes 1 and 2) (E4, E14):

- VTS = integer part of (33780 / frame rate). 33780 = 1126 × 30, so 30 fps gives 1126.
- VTS is clamped to at most 0x7FFF. A frame rate of exactly zero gives 0x7FFF.
- A frame rate above 30, or below 0.119, gives the default 0x0466.
- High byte = VTS shifted right 8, low byte = VTS AND 0xFF.

**25 fps: VTS = 33780 / 25 = 1351.2, truncated to 1351 = 0x0547** → 0x320E = 0x05,
0x320F = 0x47. (E4, E14)

AE-driven slow frame rate (E18): in linear mode the AE may request a longer frame directly as a
line count; the library clamps it to at most 0x7FFF and writes it to 0x320E/0x320F with the same
byte split, and raises the integration-time maximum to 2 × VTS − 6.

For reference only (not applicable): the 60 fps 10-bit modes use the constant 67560 instead of
33780, with default 0x0466; WDR uses 67500 (E4).

## 4. Exposure and gain

All three controls are written through the runtime register table (E7). Every entry uses delay
0 frames, device address 0x60, 2 address bytes, 1 data byte; in linear mode the table has 9
entries (section 2.1). Field meanings follow the conventional HiSilicon I2C register-table layout
(inferred).

### 4.1 Integration time (E6, E8, E4)

- Registers: 0x3E00, 0x3E01, 0x3E02.
- Input: the AE exposure value, used without scaling; clamped to at most 0xFFFF.
- Encoding: 0x3E00 = bits 15:12 of the value (in the register's low nibble); 0x3E01 =
  bits 11:4; 0x3E02 = bits 3:0 placed in the register's upper nibble (value bits 3:0 shifted left 4).
- Limits the library declares to the AE in linear mode: minimum 3, maximum 2 × VTS − 6 (e.g. 2246
  at VTS 1126, 2696 at VTS 1351); maximum target 0xFFFF, minimum target 1.
- Unit: the maximum of about twice VTS indicates the register counts half-lines (inferred).
- The sequence's initial value is 0x3E00/01/02 = 0x00/0x8C/0x40, i.e. exposure value 0x08C4
  (2244) (E2).
- Default initial exposure handed to the AE in linear mode: 0x12977 (76151), unless overridden
  (E8).

### 4.2 Analog gain (E5, E8)

- Registers: 0x3E08 (coarse), 0x3E09 (fine).
- Input unit: 1/64, so 0x40 = 1x (the AE accuracy the library declares is linear, step 1/64).
- Limits: minimum 0x40 (1x), maximum 0x0ACC (2764, about 43.2x). Targets the same.

Encoding of input A (fine values are truncated to an integer and masked to 8 bits):

| Input range | 0x3E08 (coarse) | 0x3E09 (fine) |
| --- | --- | --- |
| A < 0x80 (1x to under 2x) | 0x03 | A |
| 0x80 ≤ A < 0xAE (2x to under about 2.72x) | 0x07 | A / 2 (from the low 9 bits of A) |
| 0xAE ≤ A < 348.16 (128 × 2.72) | 0x23 | A / 2.72 |
| 348.16 ≤ A < 696.32 | 0x27 | A / (2 × 2.72) |
| 696.32 ≤ A < 1392.64 | 0x2F | A / (4 × 2.72) |
| 1392.64 ≤ A < 2785.28 | 0x3F | A / (8 × 2.72) |
| A ≥ 2785.28 (above the declared maximum, unreachable) | 0x3F | A / (16 × 2.72) |

The boundary test is strict: a band applies when 128 × n × 2.72 is greater than A, with n = 1,
2, 4, 8 tried in that order. From 0xAE upwards bit 0x20 of 0x3E08 is set and the factor 2.72 is
divided out; bit 0x20 therefore selects an extra ×2.72 stage (inferred: SmartSens high-conversion-
gain mode). Below 0xAE the coarse values 0x03 and 0x07 select 1x and 2x.

### 4.3 Digital gain (E5, E8)

- Registers: 0x3E06 (coarse), 0x3E07 (fine).
- Input unit: 1/128, so 0x80 = 1x (declared accuracy linear, step 1/128).
- Limits: minimum 0x80 (1x), maximum 0x0FF0 (4080, about 31.9x). Targets the same.

Encoding of input D: take the first n of 1, 2, 4, 8, 16 for which D < 256 × n; 0x3E07 = D / n
(integer division, low 8 bits). If none applies (D ≥ 4096), n = 32.

| n | 0x3E06 (coarse) |
| --- | --- |
| 1 (D < 0x100) | 0x00 |
| 2 (D < 0x200) | 0x01 |
| 4 (D < 0x400) | 0x03 |
| 8 (D < 0x800) | 0x07 |
| 16 (D < 0x1000) | 0x0F |
| 32 (D ≥ 0x1000) | 0x1F |

### 4.4 Registers written alongside a gain change

None. In linear mode the library writes only the 9 table registers at runtime (E7), and the gain
update changes only 0x3E06–0x3E09 (E5). There is **no gain-dependent logic register update**
(no write to any 0x33xx/0x36xx register on gain change) in this library. The register write
routine is reached only from the init sequences and the post-init flush (E12, E3). Whether the
SC2310 needs such writes for image quality is therefore UNKNOWN from this library; the stock
camera runs without them.

The gain lookup tables (E10) exist and are registered with the AE (E11), but the library
declares linear (not table) gain accuracy (E8), so they are not used for this mode (inferred).

## 5. Sensor-side image facts for the ISP

| Fact | Value | Evidence |
| --- | --- | --- |
| Bit width | 12 bits for image modes 1 and 2 (10 bits for the 60 fps modes 3 and 4) | E17, E15 |
| White level | 0x0FFF for the 12-bit modes | E17 |
| Black level | 0x00F0 (240) on all four channels; fixed, not updated with gain | E13 |
| Bayer pattern | RGGB (the DNG colour-filter pattern the library reports is R, G, G, B in a 2 × 2 repeat) | E17; that this is also the ISP Bayer setting is inferred, the library does not set the ISP pattern directly |
| Active output | 1920 × 1080 (output size registers 0x3208–0x320B = 0x0780 / 0x0438 in the sequence) | E2; register meaning inferred from the values |
| MIPI lane count, data rate | UNKNOWN; not stated anywhere in the library | E1, E15 |
| MCLK assumed by the sequence | UNKNOWN | E1, E15 |

## UNKNOWN

- The MCLK frequency the sequence's PLL settings assume (no 24/27 MHz distinction in the library).
- The MIPI data rate (and lane count) — not stated in the library.
- The sensor's power-on default VTS, in effect from stream-on until 0x320E/0x320F are written.
- Whether the post-sequence register flush runs on the first init in the stock flow.
- Whether the SC2310 needs gain-dependent logic register writes — the library performs none.
- The meaning of every sequence register beyond reset, stream, HTS, window/output size,
  exposure and gain.
