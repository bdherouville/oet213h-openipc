---
name: oet-bringup
description: Use when enabling, inventorying or debugging one OET-213H peripheral (camera, display, touch, audio, RFID, lights, buttons, network, USB, storage...). The per-peripheral checklist and the inventory techniques.
---

# Bring up one peripheral

Say first: **"Layer L1, peripheral <name>"**. One peripheral per session. No refactors.

## Checklist (the definition of done from CLAUDE.md)

1. **Know.** Read `docs/spec/INDEX.md` and `docs/spec/peripherals/<name>.md` if it exists, plus
   any `OPEN_QUESTIONS.md` entry about it. Do not redo work that is already recorded.
2. **Observe** (read-only, through `tools/oet run`): is it already detected? See the techniques below.
3. **Plan the minimal change.** Name one of defconfig, kernel config, DTS, module loading or an
   overlay script, and write down the smoke-test command that will prove it works. Kernel or DTS
   work goes to the `bringup-engineer` agent.
4. **Build, load into RAM, test.** Use `tools/oet push` plus `insmod`, or a TFTP RAM boot, which
   the user starts. Never flash.
5. **Record** with the `oet-spec` skill: fill in the peripheral page, paste the smoke-test output,
   update the `INDEX.md` row.
6. **Write** the oetd contract in the page (`get`/`set` and the tile). The status becomes `enabled`, ready for the `oetd-dev` agent.

**3 attempts per hypothesis.** After the third failure, write it to `OPEN_QUESTIONS.md`
(symptom, attempts, raw output), set the status to `blocked`, stop.

## Inventory techniques (all read-only)

```sh
tools/oet run "dmesg | grep -iE 'i2c|spi|usb|mmc|eth|snd|audio|input|gpio|uart|fb'"
tools/oet run "ls /proc/device-tree; find /proc/device-tree -name compatible | head -50"
tools/oet run "for b in /dev/i2c-*; do echo \$b; i2cdetect -y -r \${b#/dev/i2c-}; done"
tools/oet run "cat /sys/kernel/debug/gpio"      # needs debugfs: mount -t debugfs none /sys/kernel/debug
tools/oet run "cat /proc/interrupts; ls /dev/input /dev/snd /sys/class/*/ 2>/dev/null"
tools/oet run "lsmod; cat /proc/iomem"
tools/oet run "cat /sys/kernel/debug/pinctrl/*/pinmux-pins 2>/dev/null | head"
```

- `/dev/tty*` beyond the console are candidates for RFID (UART readers) or an MCU link.
- An unknown I2C address: look it up in vendor firmware strings
  (`br-ext-oet213h/imported/`; older RE notes in `../oet213h-photobooth/from-openipc/oet-photobooth/hisilicon-hi3516-firmware-re/`) before guessing.
- HiSilicon audio (AI/AO, the internal codec) and video (VI/VPSS/VO) go through the MPP modules
  loaded by `oet-s543-media`. They are not ALSA devices. The speaker amplifier enable is
  GPIO50 (see `docs/spec/peripherals/speaker.md`).
- Reading a vendor or factory binary is fine as a source. Copying its code, register tables or
  blobs into the tree is not (see `docs/upstream-CLAUDE.md`).

## Where L1 changes go

| Change | File |
| --- | --- |
| Kernel symbol | `br-ext-oet213h/imported/board/uniview/oet213h/reproducible/kernel.config` |
| DTS | `.../reproducible/ram-boot.dtsi`, appended to the in-tree `hi3516cv500-demb.dts` |
| Kernel patch | `.../reproducible/kernel.patch`, kept minimal |
| Kernel driver source | `br-ext-oet213h/imported/kernel/` (`oet_fb.c`, `oet_isp_i2c.c`) |
| Module / init loading | `contrib/oet213h/oet-start.sh` (network, media modules, vfat, oetd; called by `ram-admission-init.sh` and the eMMC inittab), plus the camera and video start scripts (`/usr/sbin/oet-camera-start`, `/usr/sbin/oet-video-start`) from the reference rootfs |

Each of these files is hash-pinned in `locks/oet213h-platform.json`, so update its sha256 in the
same change.
