---
name: oet-device
description: Use whenever you need to run a command on, copy a file to, read the console of, or reboot the OET-213H board (serial /dev/ttyUSB0 or SSH). Covers tools/oet, prompt states and console recovery.
---

# Talking to the OET-213H

Use `tools/oet` and nothing else. Never open the serial port with screen, picocom or a new script:
two readers on one tty steal bytes from each other, and an ad-hoc script will not refuse flash writes.

## Commands

```sh
tools/oet run "uname -a; cat /proc/cmdline"   # stdout = output, exit code = the command's rc
tools/oet run -t 120 "<slow cmd>"              # default timeout 15 s
tools/oet log -t 40                            # passive: watch a boot, sends nothing
tools/oet push target/armv7-unknown-linux-gnueabi/release/oetd /tmp/oetd
tools/oet run "chmod +x /tmp/oetd && /tmp/oetd --version"
tools/oet reboot
tools/oet boot oet213h-ram-x.uImage            # RAM boot from TFTP; prints U-Boot env and the boot log
```

Settings: `OET_SERIAL`, `OET_HOST_OPENIPC` (SSH; U-Boot has its own IP, `OET_HOST_UBOOT`), `OET_SSH_USER`. Load them with `source <(sed -n '/^export/p' CLAUDE.local.md)`.

Long or noisy output (full `dmesg`, `/proc/device-tree` dumps) goes to the `device-runner`
agent. Redirect to a file on the host and grep it rather than pasting it whole:
`tools/oet run "dmesg" > /tmp/claude-dmesg.txt`.

## Console states

| What you see | State | What to do |
| --- | --- | --- |
| `~ # ` or `/ # ` | Linux RAM console | `tools/oet run` works |
| `uboot # ` | U-Boot | `run` refuses. Ask the user. **A bare Enter repeats the last U-Boot command** |
| `OET_OS_RAM_ADMISSION_ONLY` (or `OET_OPENIPC_RAM_CONSOLE_READY`) then nothing | Linux booted, prompt not redrawn | `run` sends Ctrl-C itself, so just retry once |
| `TimeoutError` with empty output | board off, wrong port, or a hung foreground process | `tools/oet log -t 5`; if silent, ask the user to power-cycle |
| garbage characters | wrong baud | check `OET_BAUD=115200` |

## Recovery limits

- The device runs from RAM. A reboot loses everything pushed to `/tmp` and every loaded module.
  Rebooting back into OpenIPC means a TFTP boot from U-Boot, which is the user's call: ask.
- `run` interrupts any foreground process with Ctrl-C. Start long-running daemons with
  `cmd >/tmp/x.log 2>&1 &` (wrap them with `sh -c '...'`, because `cmd &; echo` is a syntax error).
- No flash writes, ever, without the user saying so in this turn. See CLAUDE.md, *Device access and safety*.
- If the same `run` fails 3 times, stop and report the raw output. Do not script around it.
