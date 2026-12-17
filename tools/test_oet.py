#!/usr/bin/env python3
"""Self-test for tools/oet against a fake console on a pty. Run: python3 tools/test_oet.py"""
import contextlib
import importlib.machinery
import importlib.util
import io
import os
import pty
import re
import shlex
import threading
import time
from pathlib import Path

import serial

_path = str(Path(__file__).with_name("oet"))
_spec = importlib.util.spec_from_file_location("oet", _path, loader=importlib.machinery.SourceFileLoader("oet", _path))
oet = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(oet)
oet.TFTP_SERVER, oet.HOST, oet.UBOOT_IP = "10.0.0.1", "10.0.0.2", "10.0.0.3"  # the tests never reach a network


def fake_console(fd, prompt, rc=(b"3\r\n",)):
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
                os.write(fd, tag + b"S\r\nhello\r\nworld\r\n" + tag)
                for chunk in rc:  # several chunks: the rc digits arrive in separate writes
                    os.write(fd, chunk)
                    time.sleep(0.05)
                os.write(fd, prompt)
            line = b""
        else:
            line += c


def console(prompt, **kw):
    master, slave = pty.openpty()
    threading.Thread(target=fake_console, args=(master, prompt), kwargs=kw, daemon=True).start()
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

# rc 127 delivered as "1" then "27\r\n": the whole line must be read, not the first digit.
with console(b"~ # ", rc=(b"1", b"27\r\n")) as port:
    assert oet.run(port, "nosuchcmd") == ("hello\nworld", 127)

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


def fake_silent(fd):
    """A shell that ignores Ctrl-C: the fallback must be a one-space line (a bare Enter repeats at U-Boot)."""
    assert os.read(fd, 1) == b"\x03"
    line = b""
    while (c := os.read(fd, 1)) != b"\n":
        line += c
    if line == b" ":  # anything else: no prompt, so run() times out and the test fails
        os.write(fd, b"\r\n# ")
        fake_console(fd, b"# ")


master, slave = pty.openpty()
threading.Thread(target=fake_silent, args=(master,), daemon=True).start()
with serial.Serial(os.ttyname(slave), 115200, timeout=0.2) as port:
    assert oet.run(port, "uname -a") == ("hello\nworld", 3)

with console(b"uboot # ") as port:
    try:
        oet.run(port, "ls")
        raise AssertionError("ran at U-Boot")
    except RuntimeError:
        pass

SEEN = []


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
            if line.startswith(b"setenv ipaddr "):
                SEEN.append(line.decode())
                os.write(fd, b"uboot # ")
            elif line.startswith(b"printenv"):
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
    assert SEEN == ["setenv ipaddr 10.0.0.3"], SEEN  # RAM-only ipaddr, sent once, before tftpboot
    oet.UBOOT_IP = "10.0.0.3; saveenv"
    try:
        oet.boot(port, "x.uImage", timeout=5)
        raise AssertionError("ran with a non-IP OET_HOST_UBOOT")
    except PermissionError:
        pass
    oet.UBOOT_IP = None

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
    assert SEEN == ["setenv ipaddr 10.0.0.3"], SEEN  # no OET_HOST_UBOOT: no setenv at all

# boot() refuses before touching the port (None): a file name that smuggles U-Boot commands, no TFTP server.
try:
    oet.boot(None, "x.uImage; nand erase.chip; env save")
    raise AssertionError("boot ran an injected command line")
except PermissionError:
    pass
oet.TFTP_SERVER = None
try:
    oet.boot(None, "x.uImage")
    raise AssertionError("boot without OET_TFTP_SERVER")
except RuntimeError:
    pass
oet.TFTP_SERVER = "10.0.0.1"

for cmd in ["sf erase 0 100000", "mmc write 82000000 0 10", "dd if=x of=/dev/mmcblk0p3", "sysupgrade -n",
            "fw_setenv bootargs x", "saveenv", "flash_eraseall /dev/mtd0", 'dd if=x of="/dev/mmcblk0"',
            "dd if=x of='/dev/mmcblk0'", "dd if=x of=/dev/block/mmcblk0p1", "cat x > /dev/mmcblk0p4",
            "cat x >/dev/mtd1", "cp x /dev/mtdblock1", "tee /dev/mmcblk0 < x", "install -m 0644 x /dev/mmcblk0p4",
            "mkfs.ext4 /dev/mmcblk0p4", "ubiformat /dev/mtd0", "mtd_debug erase /dev/mtd0 0 1000",
            "nand erase.chip", "nand write 82000000 0 1000", "env save", "DD if=x of=/dev/mmcblk0"]:
    assert oet.FLASH.search(cmd), cmd
    try:
        oet.run(None, cmd)
        raise AssertionError(f"not refused: {cmd}")
    except PermissionError:
        pass
for cmd in ["dd if=/dev/mmcblk0 of=/tmp/x", "mmc info", "cat /proc/mtd", "blkid /dev/mmcblk0p4",
            "mount -o ro /dev/mmcblk0p4 /mnt", "mtd_debug info /dev/mtd0", "echo x > /tmp/y", "ls /dev/"]:
    assert not oet.FLASH.search(cmd), cmd

# TCP serial-over-WiFi bridge (tcp://host:port) works identically to a local tty.
import socket as _socket
srv = _socket.socket(_socket.AF_INET, _socket.SOCK_STREAM)
srv.bind(("127.0.0.1", 0))
srv.listen(1)
tcp_port = srv.getsockname()[1]
def _fake_tcp():
    conn, _ = srv.accept()
    with conn:
        buf = b""
        while True:
            try:
                d = conn.recv(64)
            except OSError:
                return
            if not d:
                return
            for b in d:
                c = bytes([b])
                if c == b"\x03":
                    conn.sendall(b"^C\r\n~ # ")
                elif c == b"\n":
                    m = re.search(rb'__OET""(\d+)__S', buf)
                    if m:
                        t = b"__OET" + m.group(1) + b"__"
                        conn.sendall(t + b"S\r\ntcp-ok\r\n" + t + b"0\r\n~ # ")
                    buf = b""
                else:
                    buf += c
threading.Thread(target=_fake_tcp, daemon=True).start()
old_serial = oet.SERIAL
oet.SERIAL = f"tcp://127.0.0.1:{tcp_port}"
try:
    with oet.open_port() as p:
        assert oet.run(p, "echo tcp-ok") == ("tcp-ok", 0)
finally:
    oet.SERIAL = old_serial
    srv.close()

# main(): push/fetch refuse a device node before any port or network; quoting survives a "'" in the arguments.
oet.open_port = contextlib.nullcontext
for action in ("push", "fetch"):
    for dest in ("/dev/mmcblk0p1", "/tmp/../dev/mtd0"):
        try:
            oet.main([action, "x", dest])
            raise AssertionError(f"{action} to {dest}")
        except PermissionError:
            pass
oet.run = lambda port, cmd, *a: (cmd, 0)  # prints the command line that would run on the board
out = io.StringIO()
with contextlib.redirect_stdout(out):
    oet.main(["fetch", "a'b", "/tmp/it's"])
assert shlex.split(out.getvalue()) == ["tftp", "-g", "-r", "a'b", "-l", "/tmp/it's", "10.0.0.1",
                                       "&&", "chmod", "+x", "/tmp/it's"], out.getvalue()
calls = []
oet.subprocess.call = lambda args, **kw: calls.append((args, kw)) or 0
oet.main(["push", __file__, "/tmp/it's"])
(args, kw), = calls
assert shlex.split(args[-1]) == ["cat", ">", "/tmp/it's"] and "ConnectTimeout=10" in args and kw["timeout"], calls

print("ok")
