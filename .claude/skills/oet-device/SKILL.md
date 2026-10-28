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
tools/oet push build/x /run/x                  # over SSH (cat > dest)
tools/oet fetch x /run/x                       # the board pulls x from the TFTP root; /tmp is noexec, so run binaries from /run
tools/oet run "chmod +x /run/x && /run/x --version"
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

- Since the eMMC install (2026-10-27) the platform boots from the eMMC; the RAM boot (`tools/oet boot`) is the dev path.
  A reboot loses everything pushed to `/tmp` or `/run` and every loaded module. A RAM boot is a TFTP boot from U-Boot: only through `tools/oet boot`.
- `run` interrupts any foreground process with Ctrl-C. Start long-running daemons with
  `cmd >/tmp/x.log 2>&1 &` (wrap them with `sh -c '...'`, because `cmd &; echo` is a syntax error).
- No flash writes, ever, without the user saying so in this turn. See CLAUDE.md, *Device access and safety*.
- If the same `run` fails 3 times, stop and report the raw output. Do not script around it.
