#!/usr/bin/env python3
"""Prepare an offline, OS-owned CV500 application SDK from two pinned archives.

Plan by default. No firmware, bootloader utilities, services or device access.
The consumer must independently pin payload_inventory_sha256: sdk.json is an
inventory, not a signature. Original archive locations are provenance only.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import posixpath
import re
import shutil
import stat
import tarfile

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = 1
CONTRACT = 'OET213H_CV500_APPLICATION_SDK_V1'
TUPLE = 'arm-openipc-linux-gnueabi'
TOOLCHAIN_ROOT = TUPLE + '_sdk-buildroot'
ARCHIVES = {
    'toolchain': '8992c02939f46576d91f05942e9bda73fe578eaa729a075f166ef33f9a8990b1',
    'go': '63d339f0da5ab53635a56f2490a7984dfe12dfcff22ad749f63edaf590168445',
}
REVISIONS = {'openipc': 'bc04f303044036041662aa02b0dddf201cb3499c',
    'buildroot': 'c9620ac37e658d177821be85b4c9484e71e19710',
    'linux': 'ed1fe330a28e3a59d6c15627766a68fab5c62c88',
    'openhisilicon': '916e7677546120a275cad09a578df35f419293be'}
REFERENCE_ARCHIVES = {**ARCHIVES,
    'linux': '21769674b872568295612836475e32c642d2c941f05a3219023896505a091837',
    'openhisilicon': '7032754c1ff262793ff15a92722dafa5c19e7aafcd34bf21fd97a10e000d55c6'}
GO_BINARY_SHA256 = '30969f97169d7f43fe6a085873d75613adc21e30818a8c61d95bd27275df4624'
GO_VERSION_SHA256 = '25eb74b09036e1ad894fb63b86cb0f0ee53342df8d2e2e860da4ff5079607758'
HARDWARE = {'soc': 'HiSilicon Hi3516CV500', 'framebuffer': '/dev/fb1',
    'pixel_format': 'ARGB1555', 'width': 600, 'height': 1024,
    'touch': '/dev/input/event0', 'touch_controller': 'GT911'}
COMPILER = 'bin/' + TUPLE + '-gcc'
REQUIRED = ('toolchain/bin/' + TUPLE + '-gcc.br_real',
    'toolchain/libexec/gcc/' + TUPLE + '/13.3.0/cc1',
    'toolchain/lib/gcc/' + TUPLE + '/13.3.0/libgcc.a',
    'toolchain/' + TUPLE + '/bin/as', 'toolchain/' + TUPLE + '/bin/ld',
    'toolchain/' + TUPLE + '/sysroot/usr/include/stdio.h',
    'toolchain/' + TUPLE + '/sysroot/usr/lib/libc.a',
    'go/bin/go', 'go/VERSION', 'go/pkg/tool/linux_amd64/compile')
WRAPPER = b'''#!/bin/sh
set -eu
sdk_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
unset GCC_EXEC_PREFIX COMPILER_PATH LIBRARY_PATH CPATH C_INCLUDE_PATH CPLUS_INCLUDE_PATH
LD_LIBRARY_PATH="$sdk_root/toolchain/lib"
export LD_LIBRARY_PATH
exec "$sdk_root/toolchain/bin/arm-openipc-linux-gnueabi-gcc.br_real" \
    -mfloat-abi=soft \
    --sysroot="$sdk_root/toolchain/arm-openipc-linux-gnueabi/sysroot" \
    -B"$sdk_root/toolchain/arm-openipc-linux-gnueabi/bin/" \
    -B"$sdk_root/toolchain/libexec/gcc/arm-openipc-linux-gnueabi/13.3.0/" \
    -B"$sdk_root/toolchain/lib/gcc/arm-openipc-linux-gnueabi/13.3.0/" "$@"
'''


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def checksum(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def canonical(path, *, exists=True):
    path = Path(path)
    if not path.is_absolute() or '..' in path.parts or path.is_symlink() or path.resolve(strict=exists) != path:
        raise ValueError('Require an absolute canonical path without symlink parents')
    return path


def sdk_path(path, *, exists=True):
    path = canonical(path, exists=exists)
    if path.parent != ROOT or not re.fullmatch(r'output-oet213h-sdk(?:-[A-Za-z0-9_.-]+)?', path.name):
        raise ValueError('SDK must be a fresh immediate OS/output-oet213h-sdk[-name] directory')
    return path


def archive_name(name):
    value = name.rstrip('/')
    if (not value or value.startswith('/') or '\\' in value or any(ord(char) < 32 for char in value)
            or any(part in ('', '.', '..') for part in value.split('/'))):
        raise ValueError('Unsafe archive member path')
    return value


def selected(name):
    parts = PurePosixPath(name).parts
    if parts[0] == 'bin':
        return len(parts) == 2 and (parts[1].startswith(TUPLE + '-') or parts[1] == 'toolchain-wrapper')
    if name == 'lib64' or name.startswith(('lib/gcc/', 'libexec/gcc/')):
        return True
    if len(parts) == 2 and parts[0] == 'lib':
        return parts[1].startswith(('libgmp.', 'libmpfr.', 'libmpc.', 'libz.', 'libzstd.', 'libisl.',
            'libcc1.', 'libstdc++.', 'libgcc_s.')) and '.la' not in parts[1]
    for prefix in (TUPLE + '/bin', TUPLE + '/lib', TUPLE + '/sysroot/lib',
            TUPLE + '/sysroot/usr/lib', TUPLE + '/sysroot/usr/include'):
        if name == prefix or name.startswith(prefix + '/'):
            return True
    return name in (TUPLE + '/sysroot/lib32', TUPLE + '/sysroot/lib64',
        TUPLE + '/sysroot/usr/lib32', TUPLE + '/sysroot/usr/lib64')


def plan_archive(path, kind):
    prefix = TOOLCHAIN_ROOT if kind == 'toolchain' else 'go'
    entries, links, omitted = {}, {}, 0
    with tarfile.open(path, 'r:*') as archive:
        for member in archive:
            name = archive_name(member.name)
            if name == prefix:
                if not member.isdir():
                    raise ValueError('Archive root must be a directory')
                continue
            if not name.startswith(prefix + '/'):
                raise ValueError('Unexpected archive root')
            relative = name[len(prefix) + 1:]
            if kind == 'toolchain' and not selected(relative):
                omitted += 1
                continue
            if relative in entries or not (member.isdir() or member.isfile() or member.issym() or member.islnk()):
                raise ValueError('Duplicate or special selected SDK member')
            entries[relative] = member
        for name, member in entries.items():
            if member.issym():
                if (not member.linkname or member.linkname.startswith('/') or '\\' in member.linkname
                        or any(ord(char) < 32 for char in member.linkname)):
                    raise ValueError('SDK symlink must have a safe relative target')
                target = posixpath.normpath(posixpath.join(posixpath.dirname(name), member.linkname))
                if target == '..' or target.startswith('../'):
                    raise ValueError('SDK symlink escapes its archive root')
                links[name] = target
            elif member.islnk():
                link = archive_name(member.linkname)
                if not link.startswith(prefix + '/') or link[len(prefix) + 1:] not in entries:
                    raise ValueError('SDK hardlink target must be selected and contained')
                links[name] = link[len(prefix) + 1:]
            parent = PurePosixPath(name).parent
            while str(parent) != '.':
                if str(parent) in entries and not entries[str(parent)].isdir():
                    raise ValueError('SDK member has a non-directory archive ancestor')
                parent = parent.parent
        # Links must resolve through selected data; no dangling/omitted support files.
        def resolve(name, seen=()):
            if name in seen or len(seen) > 64:
                raise ValueError('Cyclic SDK archive link')
            item = entries.get(name)
            if item is None:
                if name == '.' or any(key.startswith(name + '/') for key in entries):
                    return None
                raise ValueError('SDK link target is missing from the selected compiler subset')
            return resolve(links[name], (*seen, name)) if item.issym() or item.islnk() else item
        for name, member in entries.items():
            if member.issym() or member.islnk():
                target = resolve(name)
                if member.islnk() and (target is None or not target.isfile()):
                    raise ValueError('SDK hardlink must resolve to a regular file')
    return entries, omitted


def extract_archive(path, target, entries):
    target.mkdir(mode=0o755)
    with tarfile.open(path, 'r:*') as archive:
        for name, member in entries.items():
            destination = target / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            if member.isdir():
                destination.mkdir(exist_ok=True)
                destination.chmod(0o755)
            elif member.isfile() or member.islnk():
                source = member
                while source.islnk():
                    source = entries['/'.join(PurePosixPath(source.linkname).parts[1:])]
                with archive.extractfile(source) as stream, destination.open('xb') as output:
                    shutil.copyfileobj(stream, output)
                destination.chmod(0o755 if member.mode & 0o111 else 0o644)
        # Normalize only fresh SDK directories, independently of the operator's umask.
        for directory in (target, *(path for path in target.rglob('*') if path.is_dir())):
            directory.chmod(0o755)
        # Only after regular paths exist, so writes can never follow archive symlinks.
        for name, member in entries.items():
            if member.issym():
                (target / name).symlink_to(member.linkname)


def inventory(root):
    result = {}
    for path in sorted(root.rglob('*')):
        name = path.relative_to(root).as_posix()
        if name == 'sdk.json':
            continue
        info = path.lstat()
        if stat.S_ISLNK(info.st_mode):
            resolved = path.resolve(strict=True)
            if not resolved.is_relative_to(root):
                raise ValueError('SDK symlink escapes the OS-owned output')
            result[name] = {'type': 'symlink', 'target': os.readlink(path), 'mode': stat.S_IMODE(info.st_mode)}
        elif stat.S_ISREG(info.st_mode):
            result[name] = {'type': 'file', 'sha256': digest(path), 'mode': stat.S_IMODE(info.st_mode)}
        elif stat.S_ISDIR(info.st_mode):
            result[name] = {'type': 'directory', 'mode': stat.S_IMODE(info.st_mode)}
        else:
            raise ValueError('SDK contains a special file')
    return result


def validate_sdk(path):
    root = sdk_path(path)
    report = root / 'sdk.json'
    if report.is_symlink() or not report.is_file():
        raise ValueError('SDK manifest must be regular')
    manifest = json.loads(report.read_text())
    metadata = manifest.get('metadata', {})
    if (manifest.get('schema') != SCHEMA or manifest.get('contract') != CONTRACT
            or manifest.get('hardware') != HARDWARE or metadata.get('revisions') != REVISIONS
            or metadata.get('archives') != REFERENCE_ARCHIVES or metadata.get('kernel_version') != '4.9.37'
            or manifest.get('provider_sha256') != digest(Path(__file__))
            or manifest.get('compiler_wrapper_sha256') != hashlib.sha256(WRAPPER).hexdigest()
            or any(metadata.get(name) is not False for name in ('source_closure_complete', 'board_validated', 'complete_firmware'))
            or manifest.get('imported_archive_hashes') != ARCHIVES):
        raise ValueError('SDK contract/source pins/provider differ')
    actual = inventory(root)
    payload_hash = checksum(actual)
    if actual != manifest.get('inventory') or payload_hash != manifest.get('payload_inventory_sha256'):
        raise ValueError('SDK payload inventory drift')
    for name in REQUIRED:
        path = root / name
        if not path.is_file() or not path.resolve(strict=True).is_relative_to(root):
            raise ValueError('SDK compiler/support input absent: ' + name)
    if ((root / COMPILER).read_bytes() != WRAPPER or not (root / COMPILER).stat().st_mode & 0o111
            or digest(root / 'go/bin/go') != GO_BINARY_SHA256 or digest(root / 'go/VERSION') != GO_VERSION_SHA256):
        raise ValueError('SDK compiler wrapper or pinned Go binary/version differs')
    files, watched = {}, {str(report): digest(report)}
    for name, entry in actual.items():
        path = root / name
        if entry['type'] == 'file':
            watched[str(path)] = entry['sha256']
        if path.is_file():
            resolved = path.resolve(strict=True)
            files[str(path)] = {'resolved': str(resolved), 'sha256': digest(resolved),
                'mode': stat.S_IMODE(resolved.stat().st_mode),
                'symlink': os.readlink(path) if path.is_symlink() else None}
    return {'schema': SCHEMA, 'contract': CONTRACT, 'metadata': metadata, 'hardware': HARDWARE,
        'compiler': str(root / COMPILER), 'go': str(root / 'go/bin/go'), 'goroot': str(root / 'go'),
        'sysroot': str(root / 'toolchain' / TUPLE / 'sysroot'),
        'toolchain_files': files, 'watched_files': watched, 'payload_inventory_sha256': payload_hash,
        'sdk_manifest_sha256': digest(report), 'image': {'kind': 'OS_OWNED_CV500_SDK', 'kernel_version': '4.9.37'},
        'toolchain_archive': {'sha256': ARCHIVES['toolchain']}, 'go_archive': {'sha256': ARCHIVES['go']}}


def prepare(toolchain_archive, go_archive, output, *, execute=False):
    output = sdk_path(output, exists=False)
    if os.path.lexists(output):
        raise ValueError('SDK output already exists; never overwrite or repair it in place')
    paths = {'toolchain': canonical(toolchain_archive), 'go': canonical(go_archive)}
    plans = {}
    for kind, path in paths.items():
        if not path.is_file() or digest(path) != ARCHIVES[kind]:
            raise ValueError('Pinned local SDK archive differs: ' + kind)
        plans[kind] = plan_archive(path, kind)
    result = {'status': 'host_only_sdk_plan', 'output': str(output), 'imported_archive_hashes': ARCHIVES,
        'selected_members': {kind: len(plan[0]) for kind, plan in plans.items()},
        'omitted_unrelated_members': {kind: plan[1] for kind, plan in plans.items()}}
    if not execute:
        return result
    output.mkdir(mode=0o755)
    output.chmod(0o755)
    for kind, path in paths.items():
        extract_archive(path, output / kind, plans[kind][0])
    (output / 'bin').mkdir()
    (output / 'bin').chmod(0o755)
    (output / COMPILER).write_bytes(WRAPPER)
    (output / COMPILER).chmod(0o755)
    for kind, path in paths.items():
        if digest(path) != ARCHIVES[kind]:
            raise ValueError('Read-only archive changed during SDK preparation')
    actual = inventory(output)
    metadata = {'revisions': REVISIONS, 'archives': REFERENCE_ARCHIVES, 'kernel_version': '4.9.37',
        'reference_only_archives': ['linux', 'openhisilicon'], 'source_closure_complete': False,
        'target_abi': 'ARM EABI5 glibc software float', 'toolchain_version': 'GCC13.3.0',
        'board_validated': False, 'complete_firmware': False, 'binary_imports': ['GCC13.3/toolchain/sysroot', 'Go host compiler'],
        'scope': 'Unqualified host application SDK; no firmware build, deployment, bootloader tools or target execution'}
    manifest = {**result, 'status': 'offline_sdk_prepared_not_hardware_qualified', 'schema': SCHEMA,
        'contract': CONTRACT, 'metadata': metadata, 'hardware': HARDWARE,
        'provider_sha256': digest(Path(__file__)), 'compiler_wrapper_sha256': hashlib.sha256(WRAPPER).hexdigest(),
        'archive_import_provenance': {kind: str(path) for kind, path in paths.items()},
        'inventory': actual, 'payload_inventory_sha256': checksum(actual),
        'inventory_contract': 'Consumer independently pins this root-independent digest; manifest is not a signature',
        'compiler_relocation': 'Explicit SDK-local sysroot and GCC/binutils search roots; no original build path required',
        'archive_hardlinks': 'Materialized as independent regular files; no links to source inputs'}
    with (output / 'sdk.json').open('x') as stream:
        json.dump(manifest, stream, indent=2)
        stream.write('\n')
    validated = validate_sdk(output)
    return {'status': manifest['status'], 'output': str(output),
        'payload_inventory_sha256': validated['payload_inventory_sha256'], 'compiler': validated['compiler'], 'go': validated['go']}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--toolchain-archive', type=Path, required=True)
    parser.add_argument('--go-archive', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=ROOT / 'output-oet213h-sdk')
    parser.add_argument('--execute', action='store_true')
    args = parser.parse_args()
    try:
        print(json.dumps(prepare(args.toolchain_archive, args.go_archive, args.output, execute=args.execute), indent=2))
    except (OSError, ValueError, KeyError, tarfile.TarError) as error:
        parser.exit(1, 'SDK preparation refused: ' + str(error) + '\n')


if __name__ == '__main__':
    main()
