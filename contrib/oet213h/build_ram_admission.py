#!/usr/bin/env python3
"""Explicit offline RAM composition; never loads, boots or installs firmware.

Imports one hash-pinned private recovery rootfs, replaces only init/release, and
relinks a private copy of the OS-owned kernel. Retained reference payloads are
not source-closure evidence and no application is activated. Plan by default.
"""
import argparse
import hashlib
import json
import lzma
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import zlib

import import_platform as files

ROOT = files.ROOT
REFERENCE_SHA = '1e224a7e80a1b8b5cdfd88b13f1a314a067fbcf1f408bad719fd29565f731d8a'
INIT = Path(__file__).with_name('ram-admission-init.sh')
EPOCH = 1789124434
# The eMMC boot (docs/spec/oetd-flash.md): OpenIPC's own /init and sysupgrade, unchanged, over the
# block2mtd `kernel`/`rootfs`/`rootfs_data`; the platform start is shared with the RAM /init.
SOC = 'hi3516cv500'
OET_START = Path(__file__).with_name('oet-start.sh')
INITTAB = Path(__file__).with_name('flash-inittab')
OPENIPC_INIT = ROOT / 'general/overlay/init'
SYSUPGRADE = ROOT / 'general/overlay/usr/sbin/sysupgrade'
# sysupgrade's identity: SoC from the hostname, device profile and version from os-release.
HOSTNAME = b'openipc-' + SOC.encode() + b'\n'
OS_RELEASE = (b'NAME="OpenIPC"\nID=openipc\nVERSION_ID=@RELEASE@\nGITHUB_VERSION="@RELEASE@"\n'
    b'BUILD_PLATFORM=' + SOC.encode() + b'_platform_oet213h\nBUILD_OPTION=platform\nBUILD_ID=@RELEASE@\n'
    b'PRETTY_NAME="OpenIPC OET-213H platform @RELEASE@"\n')
# The RAM image is not the eMMC system: its own version, so a sysupgrade run from a RAM boot never
# finds the rootfs image "Same version" and skips it (it did on the first install, 2026-10-27).
OS_RELEASE_RAM = OS_RELEASE.replace(b'"@RELEASE@"', b'"@RELEASE@-ram"')


def records(data):
    if not isinstance(data, bytes) or not 0 < len(data) <= 128 << 20:
        raise ValueError('CPIO size refused')
    offset, names, rows = 0, set(), []
    while True:
        start = offset
        h = data[start:start + 110]
        if len(h) != 110 or h[:6] != b'070701' or not re.fullmatch(b'[0-9a-fA-F]{104}', h[6:]):
            raise ValueError('Invalid newc header')
        mode, links = int(h[14:22], 16), int(h[38:46], 16)
        size, count = int(h[54:62], 16), int(h[94:102], 16)
        if not 1 <= count <= 4097 or size > 64 << 20:
            raise ValueError('CPIO member bound refused')
        end = start + 110 + count
        raw = data[start + 110:end]
        if len(raw) != count or raw[-1:] != b'\0' or b'\0' in raw[:-1]:
            raise ValueError('Invalid member name')
        name = raw[:-1].decode('utf-8')
        payload = (end + 3) & ~3
        offset = (payload + size + 3) & ~3
        if offset > len(data) or any(data[end:payload]) or any(data[payload + size:offset]):
            raise ValueError('Truncated member or padding')
        if name == 'TRAILER!!!':
            if size or any(data[offset:]) or len(data) - offset > 511:
                raise ValueError('Invalid trailer')
            return rows, data[start:]
        if name.startswith('./'):
            name = name[2:]
        if name != '.' and (not name or name.startswith('/') or '\\' in name or
                any(p in ('', '.', '..') for p in name.split('/')) or any(ord(c) < 32 for c in name)):
            raise ValueError('Unsafe member path')
        if name in names or len(names) >= 1024:
            raise ValueError('Duplicate or excessive members')
        names.add(name)
        rows.append((name, data[start:offset], payload - start, size, mode, links))


def member(name, content, mode):
    encoded = name.encode() + b'\0'
    header = b'070701' + b''.join(f'{v:08x}'.encode() for v in
        (0, mode, 0, 0, 1, EPOCH, len(content), 0, 0, 0, 0, len(encoded), 0))
    raw = header + encoded
    raw += bytes(-len(raw) % 4)
    return raw + content + bytes(-len(content) % 4)


# L3 app binaries the platform never runs (dropped to stay under U-Boot's 16 MiB bootm limit), and
# the stock data-extent and USB helper scripts that oetd's storage and usb backends replaced.
REMOVED = ('usr/bin/oet-capture-session', 'usr/bin/oet-jpeg', 'usr/bin/oet-store', 'usr/bin/oet-ui',
    'usr/bin/oet-web', 'usr/sbin/oet-web-start', 'usr/sbin/oet-emmc', 'usr/sbin/oet-usb')


def rewrite(data, init, added=None, removed=(), changed=None):
    """Replace init/release and the existing 0644 files in `changed` ({name: content}, `@RELEASE@`
    becomes the release); append `added` ({name: (content, mode)}) as new regular files, or
    directories when content is None;
    drop the regular files named in `removed`."""
    added, changed_in = added or {}, changed or {}
    rows, trailer = records(data)
    extra = b''.join(name.encode() + b'\0' + (content if content is not None else b'/')
        for name, (content, _) in sorted(added.items()))
    extra += b''.join(b'-' + name.encode() + b'\0' for name in sorted(removed))
    extra += b''.join(b'=' + name.encode() + b'\0' + content for name, content in sorted(changed_in.items()))
    release = hashlib.sha256(b'OET-OS-RAM-ADMISSION-v1\0' + data + init + extra).hexdigest()[:20]
    changes = {'init': init, 'etc/oet-release': (release + '\n').encode(),
        **{n: c.replace(b'@RELEASE@', release.encode()) for n, c in changed_in.items()}}
    result, changed, dropped = bytearray(), [], []
    for name, raw, pos, size, mode, links in rows:
        if name in removed:
            if not stat.S_ISREG(mode) or links != 1:
                raise ValueError('Removed member must be a regular single-link file')
            dropped.append(name)
            continue
        if name not in changes:
            result.extend(raw)
            continue
        expected = 0o755 if name == 'init' else 0o644
        if not stat.S_ISREG(mode) or stat.S_IMODE(mode) != expected or links != 1:
            raise ValueError('Delta member must be original regular single-link file')
        content = changes[name]
        result.extend(raw[:54] + f'{len(content):08x}'.encode() + raw[62:pos])
        result.extend(content)
        result.extend(bytes(-len(content) % 4))
        changed.append(name)
    if set(changed) != set(changes) or set(dropped) != set(removed):
        raise ValueError('Missing delta members')
    for name, (content, mode) in sorted(added.items()):
        # content None: a directory
        result.extend(member(name, content or b'', (stat.S_IFREG if content is not None else stat.S_IFDIR) | mode))
    result.extend(trailer)
    after, tail = records(bytes(result))
    if tail != trailer or [r[0] for r in rows if r[0] not in removed] + sorted(added) != [r[0] for r in after]:
        raise ValueError('CPIO structure changed')
    if any(a[1] != b[1] for a, b in zip([r for r in rows if r[0] not in removed], after) if a[0] not in changes):
        raise ValueError('Unrelated member changed')
    return bytes(result), release, len(rows)


def uimage(payload, name, stamp=EPOCH):
    # Stock U-Boot refuses more: "Image too large: increase CONFIG_SYS_BOOTM_LEN" at 16809128 bytes (2026-10-25).
    if len(payload) + 64 > 16 << 20 or len(name.encode('ascii')) > 32:
        raise ValueError('Image extent/name refused')
    h = struct.pack('>7I4B32s', 0x27051956, 0, stamp, len(payload),
                    0x80008000, 0x80008000, zlib.crc32(payload), 5, 2, 2, 0, name.encode())
    return h[:4] + struct.pack('>I', zlib.crc32(h)) + h[8:] + payload


def flash_kernel(payload, version):
    """The eMMC `kernel` image: sysupgrade reads the SoC as the third `-` field of the name and
    rewrites the kernel only when the header time differs, so the time follows the payload."""
    stamp = EPOCH + int(hashlib.sha256(payload).hexdigest()[:5], 16)
    return uimage(payload, f'Linux-{version}-{SOC}', stamp)


def os_tar(out, paths):
    """The OS update asset (oetd update.rs, docs/spec/oetd-update.md): a plain ustar of the two sysupgrade
    images, owner root and time 0, so the same images give the same bytes."""
    with tarfile.open(out, 'w', format=tarfile.USTAR_FORMAT) as t:
        for p in paths:
            info = tarfile.TarInfo(p.name)
            info.size, info.mode = p.stat().st_size, 0o644
            with p.open('rb') as f:
                t.addfile(info, f)


def preinstall_entries(paths):
    """Validate --preinstall-app paths and return {squashfs_rel_path: (bytes, 0o644)}."""
    extra = {}
    for raw in paths or ():
        p = files.regular(raw)
        if not p.name.endswith('.tar'):
            raise ValueError('Preinstall app must be a .tar file: ' + str(p))
        dest = 'usr/share/oetd/preinstall/' + p.name
        if dest in extra:
            raise ValueError('Duplicate preinstall app filename: ' + p.name)
        extra[dest] = (p.read_bytes(), 0o644)
    return extra


def squashfs(data, files, out, tmp, mksquashfs='mksquashfs', extra=None):
    """The cpio `data` as a squashfs at `out`, with the regular members in `files` ({name: content})
    replaced and `extra` ({name: (content, mode)}) added as root:root regular files.
    Owners and device nodes, which a user cannot create, go through a mksquashfs pseudo file."""
    rows, _ = records(data)
    root, pseudo, dirs, links = tmp / 'rootfs', [], [], {}
    root.mkdir()
    for name, raw, pos, size, mode, nlink in rows:
        if name == '.':
            continue
        h = raw[:110]
        uid, gid, perm = int(h[22:30], 16), int(h[30:38], 16), stat.S_IMODE(mode)
        path, content = root / name, files.get(name, raw[pos:pos + size])
        if stat.S_ISDIR(mode):
            path.mkdir()
            dirs.append((path, perm))
        elif stat.S_ISLNK(mode):
            os.symlink(content.decode(), path)
        elif stat.S_ISREG(mode):
            # newc hard links: every name but the last has no data.
            links.setdefault(h[6:14], []).append(path) if nlink > 1 else None
            if size or nlink == 1:
                path.write_bytes(content)
                os.chmod(path, perm)
        elif stat.S_ISCHR(mode) or stat.S_ISBLK(mode):
            kind = 'c' if stat.S_ISCHR(mode) else 'b'
            pseudo.append(f'{name} {kind} {perm:o} {uid} {gid} {int(h[78:86], 16)} {int(h[86:94], 16)}')
            continue
        else:
            raise ValueError('Unsupported member type: ' + name)
        pseudo.append(f'{name} m {perm:o} {uid} {gid}')  # the owners of the cpio, not the builder's
    for name, (content, perm) in sorted((extra or {}).items()):
        rel = Path(name)
        if rel.is_absolute() or '..' in rel.parts or (root / rel).exists():
            raise ValueError('Invalid or duplicate extra squashfs member: ' + name)
        for parent in reversed(rel.parents):
            if str(parent) == '.':
                continue
            p = root / parent
            if not p.exists():
                p.mkdir()
                dirs.append((p, 0o755))
                pseudo.append(f'{parent.as_posix()} m 755 0 0')
        path = root / rel
        path.write_bytes(content)
        os.chmod(path, perm)
        pseudo.append(f'{name} m {perm:o} 0 0')
    for group in links.values():
        src = next(p for p in group if p.exists())
        for p in group:
            if p != src:
                os.link(src, p)
    for path, perm in reversed(dirs):
        os.chmod(path, perm)
    (tmp / 'pseudo').write_text(''.join(line + '\n' for line in pseudo))
    subprocess.run([mksquashfs, str(root), str(out), '-noappend', '-comp', 'xz', '-root-uid', '0', '-root-gid', '0', '-no-xattrs',
        '-mkfs-time', str(EPOCH), '-all-time', str(EPOCH), '-pf', str(tmp / 'pseudo'), '-quiet', '-no-progress'],
        check=True, timeout=600, stdout=subprocess.DEVNULL)
    for path, _ in dirs:
        os.chmod(path, 0o700)
    shutil.rmtree(root)


def build(reference, output, execute=False, platform=None, preinstall_apps=None):
    preinstall = preinstall_entries(preinstall_apps)
    reference = files.regular(reference)
    files.checked(reference, REFERENCE_SHA)
    output = files.canonical(output, exists=False)
    if output.parent != ROOT / 'build' or os.path.lexists(output):
        raise ValueError('Fresh immediate OS build output required')
    platform = files.canonical(platform or ROOT / 'build/oet213h-platform-first')
    proof = files.read_json(platform / 'platform.json')
    if proof.get('status') != 'platform_packages_built_not_boot_qualified':
        raise ValueError('Native platform build required')
    source = platform / 'output/build/linux-custom'
    host = platform / 'output/host'
    dtb = 'arch/arm/boot/dts/hi3516cv500-demb.dtb'
    dtb_sha = files.digest(source / dtb)  # the DTS inputs are pinned in the lock; the DTB is recorded, not pinned
    config = files.regular(source / '.config').read_text()
    if config.splitlines().count('CONFIG_INITRAMFS_SOURCE=""') != 1:
        raise ValueError('Unexpected platform initramfs config')
    oetd = files.regular(platform / 'output/target/usr/sbin/oetd')
    # The JPEG encoder for `stream jpeg`: the reference rootfs has no open_jpege, so the platform build's goes in.
    jpege = files.regular(platform / 'output/target/lib/modules/4.9.37/extra/open_jpege.ko')
    added = {'usr/sbin/oetd': (oetd.read_bytes(), 0o755), 'lib/modules/open_jpege.ko': (jpege.read_bytes(), 0o644), 'usr/sbin/oet-start': (OET_START.read_bytes(), 0o755),
        'usr/sbin/sysupgrade': (SYSUPGRADE.read_bytes(), 0o755), 'etc/inittab': (INITTAB.read_bytes(), 0o644),
        'overlay': (None, 0o755), 'rom': (None, 0o755)}  # OpenIPC's /init: the overlay, and the old root after pivot_root
    data, release, count = rewrite(reference.read_bytes(), INIT.read_bytes(), added, REMOVED,
                                   {'etc/hostname': HOSTNAME, 'usr/lib/os-release': OS_RELEASE_RAM})
    report = {'status': 'offline_plan_no_device', 'reference_sha256': REFERENCE_SHA,
        'dtb_sha256': dtb_sha, 'release': release, 'preserved_entries': count,
        'changed_payloads': ['init', 'etc/oet-release', 'etc/hostname', 'usr/lib/os-release', *sorted(added)],
        'removed_payloads': list(REMOVED),
        'preinstall_apps': sorted(preinstall),
        'device_accessed': False,
        'applications_activated': False, 'storage_automount': False,
        'source_closure_complete': False, 'boot_qualified': False,
        'builder_sha256': files.digest(Path(__file__)), 'init_sha256': files.digest(INIT),
        'oetd_sha256': files.digest(oetd)}
    if not execute:
        return report
    output.mkdir(mode=0o700)
    os.chmod(output, 0o700)
    for name in ('images', 'home', 'tmp'):
        (output / name).mkdir(mode=0o700)
    try:
        shutil.copyfile(reference, output / 'reference.cpio')
        (output / 'images/rootfs.cpio').write_bytes(data)
        for script in (INIT, OET_START, OPENIPC_INIT, SYSUPGRADE):
            subprocess.run(['/bin/sh', '-n', str(script)], check=True, timeout=10)
        kernel = output / 'linux'
        shutil.copytree(source, kernel, symlinks=True)
        (kernel / '.config').write_text(config.replace('CONFIG_INITRAMFS_SOURCE=""',
            'CONFIG_INITRAMFS_SOURCE="${BR_BINARIES_DIR}/rootfs.cpio"', 1))
        for rel in ('usr/initramfs_data.cpio.xz', 'usr/.initramfs_data.cpio.xz.cmd',
                'usr/.initramfs_data.cpio.d', 'usr/initramfs_data.o',
                'usr/.initramfs_data.o.cmd', 'usr/built-in.o', 'usr/.built-in.o.cmd'):
            p = kernel / rel
            if p.exists():
                if p.is_symlink() or not p.is_file():
                    raise ValueError('Unsafe private generated artifact')
                p.unlink()
        env = {'PATH': str(host / 'bin') + ':/usr/bin:/bin:/usr/sbin:/sbin',
            'HOME': str(output / 'home'), 'TMPDIR': str(output / 'tmp'), 'LC_ALL': 'C',
            'TZ': 'UTC', 'ARCH': 'arm', 'BR_BINARIES_DIR': str(output / 'images'),
            'KBUILD_BUILD_USER': 'oet', 'KBUILD_BUILD_HOST': 'reproducible',
            'KBUILD_BUILD_VERSION': '1', 'KBUILD_BUILD_TIMESTAMP': 'Fri Sep 11 11:00:34 UTC 2026',
            'SOURCE_DATE_EPOCH': str(EPOCH), 'CCACHE_DISABLE': '1', 'GIT_DIR': '.',
            'XZ_DEFAULTS': '--threads=1'}
        argv = ['make', '--no-print-directory', '-C', str(kernel), '-j' + str(os.cpu_count() or 2), 'ARCH=arm',
            'CROSS_COMPILE=' + str(host / 'bin/arm-openipc-linux-gnueabi-'),
            'HOSTCC=/usr/bin/gcc', 'HOSTCFLAGS=-O2 -fcommon -std=gnu17',
            'KCFLAGS=-Wno-attribute-alias', 'WERROR=0', 'REGENERATE_PARSERS=1', 'zImage']
        with (output / 'kernel-build.log').open('xb') as log:
            subprocess.run([*argv[:-1], 'olddefconfig'], env=env, stdout=log,
                           stderr=subprocess.STDOUT, check=True, timeout=120)
            def options(text):
                return dict(line.split('=', 1) for line in text.splitlines()
                            if line.startswith('CONFIG_') and '=' in line)
            before, after = options(config), options((kernel / '.config').read_text())
            delta = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
            if not set(delta) <= {'CONFIG_INITRAMFS_SOURCE', 'CONFIG_INITRAMFS_ROOT_UID', 'CONFIG_INITRAMFS_ROOT_GID'}:
                raise ValueError('Unexpected kernel configuration changes: ' + repr(delta))
            report['kernel_config_delta'] = delta
            subprocess.run(argv, env=env, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=1800)
        if files.digest(kernel / dtb) != dtb_sha:
            raise ValueError('DTB changed by the RAM relink')
        compressed = (kernel / 'usr/initramfs_data.cpio.xz').read_bytes()
        if lzma.decompress(compressed) != data:
            raise ValueError('Compiled initramfs differs from composed archive')
        payload = (kernel / 'arch/arm/boot/zImage').read_bytes() + (kernel / dtb).read_bytes()
        image = uimage(payload, 'OET-OS-RAM:' + release)
        (output / 'images/uImage').write_bytes(image)
        # The eMMC images, for sysupgrade: the platform kernel without initramfs, and the same rootfs
        # as a squashfs with OpenIPC's /init.
        version = files.regular(source / 'include/config/kernel.release').read_text().strip()
        flash = flash_kernel((source / 'arch/arm/boot/zImage').read_bytes() + (source / dtb).read_bytes(), version)
        (output / f'images/uImage.{SOC}').write_bytes(flash)
        rootfs = output / f'images/rootfs.squashfs.{SOC}'
        flash_files = {'init': OPENIPC_INIT.read_bytes(), 'usr/lib/os-release': OS_RELEASE.replace(b'@RELEASE@', release.encode())}
        squashfs(data, flash_files, rootfs, output / 'tmp', shutil.which('mksquashfs') or '/sbin/mksquashfs', extra=preinstall)
        if rootfs.stat().st_size > 304 << 20:
            raise ValueError('rootfs over the 304 MiB rootfs partition')
        os_tar(output / 'images/oet213h-os.tar', [output / f'images/uImage.{SOC}', rootfs])
        if files.regular(source / '.config').read_text() != config:
            raise ValueError('Original kernel config changed')
        files.checked(reference, REFERENCE_SHA)
        report.update(status='admission_ram_built_not_boot_qualified',
            image_sha256=hashlib.sha256(image).hexdigest(), image_bytes=len(image),
            rootfs_sha256=hashlib.sha256(data).hexdigest(), command=argv,
            flash_kernel_sha256=hashlib.sha256(flash).hexdigest(), flash_kernel_bytes=len(flash),
            flash_rootfs_sha256=files.digest(rootfs), flash_rootfs_bytes=rootfs.stat().st_size)
    except BaseException as error:
        report.update(status='failed_not_for_boot', error=str(error))
        raise
    finally:
        (output / 'admission.json').write_text(json.dumps(report, indent=2) + '\n')
    return report


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--reference-rootfs', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--platform', type=Path, help='platform build directory (default build/oet213h-platform-first)')
    parser.add_argument('--preinstall-app', action='append', type=Path, default=[], metavar='TAR',
        help='absolute path to an app .tar to preinstall in flash rootfs (repeatable)')
    parser.add_argument('--execute', action='store_true')
    args = parser.parse_args()
    print(json.dumps(build(args.reference_rootfs, args.output, args.execute, args.platform, args.preinstall_app), indent=2))
