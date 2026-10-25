# SoC temperature (`temp`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | the Hi3516CV500 on-chip T-sensor, in the MISC block (`12030000-12037fff : misc`) | measured (`/proc/iomem`) |
| Control | 0x120300B4 reads `0xC0400000` after boot: already enabled, by an unknown agent (U-Boot or kernel). Nothing is written | measured |
| Readings | 0x120300BC, 0x120300C0, 0x120300C4: two 10-bit codes per word (`0x02150215`). The low 10 bits of 0x120300BC are used | measured |
| Conversion | °C = (code − 117) × 165 / 798 − 40 | inferred: the formula OpenIPC's ipctool uses for the CV500/DV300 family. Not checked against a reference thermometer |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | none. No thermal driver (`/sys/class/thermal` is absent); reads go through `/dev/mem` |
| DTS node | none |
| Device node | `devmem 0x120300bc 32` |
| Loaded by | — |

## Smoke test (read-only)

```sh
tools/oet run "v=\$((\$(devmem 0x120300bc 32) & 0x3ff)); echo code=\$v milliC=\$(( (v-117)*165000/798 - 40000 ))"
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, fresh RAM boot of `oet213h-ram-media.uImage` (boot_id `0d9f572f-b56d-4a3a-917c-63ccef1fffbb`), case open on the bench.
Registers as found:

```text
0x120300b0 0x003C0C71
0x120300b4 0xC0400000
0x120300b8 0x00000001
0x120300bc 0x02150215
0x120300c0 0x02150215
0x120300c4 0x02150215
```

Smoke test at idle, then with two busy-loop shells for 60 s, then 40 s after they stop:

```text
idle code=534 milliC=46221
load30s code=539 milliC=47255
load60s code=540 milliC=47462
cool40s code=535 milliC=46428
```

The code follows the CPU load and comes back down, so it is a live temperature reading.

## oetd

- Kind: state, polled (every 10 s is enough)
- `get`: `{"celsius": 46.2}`
- `set`: none
- Screen tile: SoC temperature in °C

## Known limits

- The absolute value depends on the inferred formula, which is not calibrated. The trend is reliable.
- Who enables the sensor at boot is unknown. If a later image boots with 0x120300B4 = 0, enabling it is a write to a MISC register, to be checked first.
