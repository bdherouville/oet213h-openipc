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
import zlib

import import_platform as files

ROOT = files.ROOT
REFERENCE_SHA = '1e224a7e80a1b8b5cdfd88b13f1a314a067fbcf1f408bad719fd29565f731d8a'
DTB_SHA = 'b1283f85e1280dd7e130e6caaad024478f6c7999e22fdbb467123df487959171'
INIT = Path(__file__).with_name('ram-admission-init.sh')
EPOCH = 1789124434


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


# L3 app binaries the platform never runs; dropped to stay under U-Boot's 16 MiB bootm limit.
REMOVED = ('usr/bin/oet-web',)


def rewrite(data, init, added=None, removed=()):
    """Replace init/release; append `added` ({name: (content, mode)}) as new regular files;
    drop the regular files named in `removed`."""
    added = added or {}
    rows, trailer = records(data)
    extra = b''.join(name.encode() + b'\0' + content for name, (content, _) in sorted(added.items()))
    extra += b''.join(b'-' + name.encode() + b'\0' for name in sorted(removed))
    release = hashlib.sha256(b'OET-OS-RAM-ADMISSION-v1\0' + data + init + extra).hexdigest()[:20]
    changes = {'init': init, 'etc/oet-release': (release + '\n').encode()}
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
        result.extend(member(name, content, stat.S_IFREG | mode))
    result.extend(trailer)
    after, tail = records(bytes(result))
    if tail != trailer or [r[0] for r in rows if r[0] not in removed] + sorted(added) != [r[0] for r in after]:
        raise ValueError('CPIO structure changed')
    if any(a[1] != b[1] for a, b in zip([r for r in rows if r[0] not in removed], after) if a[0] not in changes):
        raise ValueError('Unrelated member changed')
    return bytes(result), release, len(rows)


def uimage(payload, name):
    # Stock U-Boot refuses more: "Image too large: increase CONFIG_SYS_BOOTM_LEN" at 16809128 bytes (2026-10-25).
    if len(payload) + 64 > 16 << 20 or len(name.encode('ascii')) > 32:
        raise ValueError('Image extent/name refused')
    h = struct.pack('>7I4B32s', 0x27051956, 0, EPOCH, len(payload),
                    0x80008000, 0x80008000, zlib.crc32(payload), 5, 2, 2, 0, name.encode())
    return h[:4] + struct.pack('>I', zlib.crc32(h)) + h[8:] + payload


def build(reference, output, execute=False, platform=None):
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
    files.checked(source / dtb, DTB_SHA)
    config = files.regular(source / '.config').read_text()
    if config.splitlines().count('CONFIG_INITRAMFS_SOURCE=""') != 1:
        raise ValueError('Unexpected platform initramfs config')
    oetd = files.regular(platform / 'output/target/usr/sbin/oetd')
    data, release, count = rewrite(reference.read_bytes(), INIT.read_bytes(),
                                   {'usr/sbin/oetd': (oetd.read_bytes(), 0o755)}, REMOVED)
    report = {'status': 'offline_plan_no_device', 'reference_sha256': REFERENCE_SHA,
        'dtb_sha256': DTB_SHA, 'release': release, 'preserved_entries': count,
        'changed_payloads': ['init', 'etc/oet-release', 'usr/sbin/oetd'], 'removed_payloads': list(REMOVED),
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
        subprocess.run(['/bin/sh', '-n', str(INIT)], check=True, timeout=10)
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
        argv = ['make', '--no-print-directory', '-C', str(kernel), '-j6', 'ARCH=arm',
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
        files.checked(kernel / dtb, DTB_SHA)
        compressed = (kernel / 'usr/initramfs_data.cpio.xz').read_bytes()
        if lzma.decompress(compressed) != data:
            raise ValueError('Compiled initramfs differs from composed archive')
        payload = (kernel / 'arch/arm/boot/zImage').read_bytes() + (kernel / dtb).read_bytes()
        image = uimage(payload, 'OET-OS-RAM:' + release)
        (output / 'images/uImage').write_bytes(image)
        if files.regular(source / '.config').read_text() != config:
            raise ValueError('Original kernel config changed')
        files.checked(reference, REFERENCE_SHA)
        report.update(status='admission_ram_built_not_boot_qualified',
            image_sha256=hashlib.sha256(image).hexdigest(), image_bytes=len(image),
            rootfs_sha256=hashlib.sha256(data).hexdigest(), command=argv)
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
    parser.add_argument('--execute', action='store_true')
    args = parser.parse_args()
    print(json.dumps(build(args.reference_rootfs, args.output, args.execute, args.platform), indent=2))
