# RTC (`rtc`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part | SoC RTC at 0x12080000; backup cell CR2032 | measured E#rtc-wdt; INDEX |
| Bus | internal (SoC) | measured |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel config / module | `hibvt_rtc`, built in; the kernel sets the system clock from it at boot |
| DTS node | in-tree `12080000.rtc` |
| Device node / sysfs | `/dev/rtc0`, `/sys/class/rtc/rtc0/{name,date,time}` (name `12080000.rtc`) |
| Loaded by | the kernel at boot |

## Smoke test

```sh
tools/oet run "dmesg | grep -i rtc; hwclock -u -r; date -u"
```

## Evidence

2026-10-25, unit `48:ea:63:xx:xx:aa`, RAM image `oet213h-ram-media.uImage`. At first the RTC held an unset time that was still counting (it had been running since some
earlier power-up and had never been set). Stock never wrote it, or it lost its time at some point:

```text
1970-01-01
12:57:53
Thu Jan  1 12:57:53 1970  0.000000 seconds
Thu Jan  1 12:57:58 1970  0.000000 seconds
```

Set from the host clock (`date -u -s …; hwclock -u -w`), then read back 3 s apart (host `10:00:58 UTC`):

```text
Sun Oct 25 10:00:54 2026  0.000000 seconds
Sun Oct 25 10:00:57 2026  0.000000 seconds
```

Fresh RAM boot (`tools/oet boot`, boot_id `0d9f572f-b56d-4a3a-917c-63ccef1fffbb`), smoke test (host `10:01:45 UTC`):

```text
hibvt_rtc 12080000.rtc: rtc core: registered 12080000.rtc as rtc0
hibvt_rtc 12080000.rtc: RTC driver for hibvt enabled
hibvt_rtc 12080000.rtc: setting system clock to 2026-10-25 10:01:39 UTC (1792922499)
Sun Oct 25 10:01:44 2026  0.000000 seconds
Sun Oct 25 10:01:44 UTC 2026
```

## oetd

- Kind: state
- `get`: `{"time": "2026-10-25T10:01:44Z", "valid": true}`. `valid` is false while the year is before 2026, so an unset clock reads as invalid.
- `set`: an ISO time such as `2026-10-25T10:01:44Z` (oetd/src/backend/rtc.rs:42) → `date -u -s` plus `hwclock -u -w`. An app with network access can sync it.
- Screen tile: the clock, greyed while `valid` is false

## Known limits

- Retention across a **power cut** (the CR2032) is not tested: the reboot above was warm. The 1970 reading before the test suggests the battery may be flat or missing.
- No NTP client is configured in the image.
