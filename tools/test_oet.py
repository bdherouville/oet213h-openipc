#!/usr/bin/env python3
"""Self-test for tools/oet against a fake console on a pty. Run: python3 tools/test_oet.py"""
import importlib.machinery
import os
import pty
import re
import threading
import time
from pathlib import Path

import serial

oet = importlib.machinery.SourceFileLoader("oet", str(Path(__file__).with_name("oet"))).load_module()


def fake_console(fd, prompt):
    line = b""
    while True:
        try:
            c = os.read(fd, 1)
        except OSError:
            return
        if c == b"\x03":
            os.write(fd, b"^C\r\n" + prompt)
        elif c == b"\n":
            os.write(fd, b"\r\n".join(line[i:i + 40] for i in range(0, len(line), 40)) + b"\r\n")  # echo, wrapped like ash
            m = re.search(rb'echo __OET""(\d+)__\$\?', line)
            if m:  # what ash prints once it has removed the "" quoting
                tag = b"__OET" + m.group(1) + b"__"
                os.write(fd, tag + b"S\r\nhello\r\nworld\r\n" + tag + b"3\r\n" + prompt)
            line = b""
        else:
            line += c


def console(prompt):
    master, slave = pty.openpty()
    threading.Thread(target=fake_console, args=(master, prompt), daemon=True).start()
    return serial.Serial(os.ttyname(slave), 115200, timeout=0.2)


with console(b"~ # ") as port:
    assert oet.run(port, "cat /proc/version") == ("hello\nworld", 3)
    assert oet.run(port, "cat /sys/class/net/eth0/address; ip -4 addr show eth0; uname -a") == ("hello\nworld", 3)
    # Pad the command so the 40-column wrap falls between "$" and "?".
    tag = f'__OET""{os.getpid()}__'
    cmd = "true"
    while len(f"echo {tag}S; {cmd}; echo {tag}$") % 40:
        cmd += " "
    assert oet.run(port, cmd) == ("hello\nworld", 3)

def fake_login(fd):
    """Stock console: login: -> user -> Password: -> shell; then behaves like fake_console."""
    line = b""
    while True:
        c = os.read(fd, 1)
        if c == b"\x03":
            os.write(fd, b"^C\r\nroot login: ")
        elif c == b"\n":
            if line == b"root":
                os.write(fd, b"root\r\nPassword: ")
            elif line == b"secret":
                os.write(fd, b"\r\n# ")
                return fake_console(fd, b"# ")
            line = b""
        else:
            line += c


oet.CONSOLE_PASSWORD = "secret"
master, slave = pty.openpty()
threading.Thread(target=fake_login, args=(master,), daemon=True).start()
with serial.Serial(os.ttyname(slave), 115200, timeout=0.2) as port:
    assert oet.run(port, "uname -a") == ("hello\nworld", 3)

with console(b"uboot # ") as port:
    try:
        oet.run(port, "ls")
        raise AssertionError("ran at U-Boot")
    except RuntimeError:
        pass

def fake_uboot(fd):
    line = b""
    while True:
        try:
            c = os.read(fd, 1)
        except OSError:
            return
        if c == b"\x03":
            os.write(fd, b"<INTERRUPT>\r\nuboot # ")
        elif c == b"\r":
            os.write(fd, line + b"\r\n")
            if line.startswith(b"printenv"):
                os.write(fd, b"ethaddr=00:11:22:33:44:55\r\nuboot # ")
            elif line.startswith(b"tftpboot"):
                os.write(fd, b"Bytes transferred = 16581184\r\nuboot # ")
            elif line.startswith(b"bootm"):
                os.write(fd, b"Starting kernel ...\r\nOET_OS_RAM_ADMISSION_ONLY\r\n~ # ")
            line = b""
        else:
            line += c


master, slave = pty.openpty()
threading.Thread(target=fake_uboot, args=(master,), daemon=True).start()
with serial.Serial(os.ttyname(slave), 115200, timeout=0.2) as port:
    oet.boot(port, "x.uImage", timeout=5)

# A panicked board: Ctrl-C does nothing until the user's power cycle reaches U-Boot's countdown.
def fake_panic(fd):
    os.read(fd, 1)  # the first Ctrl-C, lost in the panic
    time.sleep(0.5)
    os.write(fd, b"U-Boot 2016.11\r\nHit any key to stop autoboot: 30 ")
    fake_uboot(fd)


master, slave = pty.openpty()
threading.Thread(target=fake_panic, args=(master,), daemon=True).start()
with serial.Serial(os.ttyname(slave), 115200, timeout=0.2) as port:
    oet.boot(port, "x.uImage", timeout=5, wait=10)

for cmd in ["sf erase 0 100000", "mmc write 82000000 0 10", "dd if=x of=/dev/mmcblk0p3", "sysupgrade -n",
            "fw_setenv bootargs x", "saveenv"]:
    assert oet.FLASH.search(cmd), cmd
    try:
        oet.run(None, cmd)
        raise AssertionError(f"not refused: {cmd}")
    except PermissionError:
        pass
for cmd in ["dd if=/dev/mmcblk0 of=/tmp/x", "mmc info", "cat /proc/mtd"]:
    assert not oet.FLASH.search(cmd), cmd

print("ok")
