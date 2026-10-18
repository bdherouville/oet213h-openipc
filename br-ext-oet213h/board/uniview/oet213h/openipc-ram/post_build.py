#!/usr/bin/env python3
"""Install the RAM-console safety overrides after OpenIPC's native post-build.

Buildroot calls this hook with its TARGET_DIR.  It intentionally touches only
the five startup controls below and never runs or replaces native payloads.
"""
import os
from pathlib import Path
import stat
import sys
import tempfile


INIT = b"""#!/bin/sh
# RAM-console PID 1.  Do not source host or target startup configuration.
unset ENV BASH_ENV
PATH=/bin:/sbin:/usr/bin:/usr/sbin
export PATH
mount -t proc -o nosuid,nodev,noexec proc /proc || exit 1
mount -t sysfs -o nosuid,nodev,noexec sysfs /sys || exit 1
mount -t devtmpfs -o nosuid,noexec devtmpfs /dev || exit 1
mount -t tmpfs -o mode=1777,nosuid,nodev,noexec tmpfs /tmp || exit 1
echo OET_OPENIPC_RAM_CONSOLE_READY
exec /usr/bin/env -i PATH=/bin:/sbin:/usr/bin:/usr/sbin HOME=/ TERM=linux /bin/sh
exit 1
"""

OVERRIDES = {
    "init": (INIT, 0o755),
    "etc/mdev.conf": (b"", 0o644),
    "lib/mdev/automount.sh": (b"#!/bin/sh\nexit 0\n", 0o755),
    "etc/init.d/rcS": (b"#!/bin/sh\nexit 0\n", 0o755),
    "etc/inittab": (b"::sysinit:/bin/true\n", 0o644),
}


def refuse(message):
    raise ValueError(f"refusing unsafe OpenIPC RAM target: {message}")


def lstat(path):
    try:
        return path.lstat()
    except FileNotFoundError:
        return None


def require_directory(path):
    info = lstat(path)
    if info is None:
        path.mkdir(mode=0o755)
        info = lstat(path)
    if stat.S_ISLNK(info.st_mode):
        refuse(f"destination path is a symlink: {path}")
    if not stat.S_ISDIR(info.st_mode):
        refuse(f"destination parent is not a directory: {path}")


def checked_target(argument):
    supplied = Path(argument)
    if ".." in supplied.parts:
        refuse("target directory must not contain parent traversal")
    absolute = supplied.absolute()
    current = Path(absolute.anchor)
    for part in absolute.parts[1:]:
        current /= part
        info = lstat(current)
        if info is not None and stat.S_ISLNK(info.st_mode):
            refuse(f"target path contains a symlink: {current}")
    info = lstat(absolute)
    if info is None or not stat.S_ISDIR(info.st_mode):
        refuse(f"target directory is absent or invalid: {absolute}")
    if absolute == Path("/"):
        refuse("target directory must not be the live root")
    return absolute


def destination(target, relative):
    result = target
    for part in Path(relative).parent.parts:
        if part != ".":
            result /= part
            require_directory(result)
    final = target / relative
    info = lstat(final)
    if info is not None and stat.S_ISLNK(info.st_mode):
        refuse(f"destination is a symlink: {final}")
    if info is not None and not stat.S_ISREG(info.st_mode):
        refuse(f"destination is not a regular file: {final}")
    return final


def write_regular(path, content, mode):
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".openipc-ram-",
                                     delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(content)
            stream.flush()
            os.fchmod(stream.fileno(), mode)
        except BaseException:
            temporary.unlink(missing_ok=True)
            raise
    os.replace(temporary, path)


def install(target_argument):
    target = checked_target(target_argument)
    planned = {name: destination(target, name) for name in OVERRIDES}
    for name, (content, mode) in OVERRIDES.items():
        write_regular(planned[name], content, mode)


def main(argv):
    if len(argv) != 2:
        raise ValueError("usage: post_build.py TARGET_DIR")
    install(argv[1])


if __name__ == "__main__":
    try:
        main(sys.argv)
    except (OSError, ValueError) as error:
        print(error, file=sys.stderr)
        sys.exit(2)
