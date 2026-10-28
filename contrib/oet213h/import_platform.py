#!/usr/bin/env python3
"""Plan by default; import only verified S543 platform sources into fresh OS slots.

One-time migration reads an explicit local reference and recovered source tree.
It installs no firmware, prebuilt programs/modules, applications, startup,
calibration or credentials. Optional archives (including binary toolchain/SDK
inputs) are copied into an OS-owned ignored cache;
subsequent configuration needs neither the reference repository nor its outputs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat

ROOT = Path(__file__).resolve().parents[2]
EXTERNAL = ROOT / 'br-ext-oet213h'
INPUTS = EXTERNAL / 'imported'
LOCK = ROOT / 'locks/oet213h-platform.json'
CACHE = ROOT / 'build/oet213h-platform-cache'
BUNDLE_SHA256 = '2456b33ba3d3e4fbf5407023e96933c94590f4e4048dedf790fe270793dd909e'
NATIVE_CONFIGURATION_SHA256 = '131560020e1d63d790a5d00d2062d14df4b4e03b552b72c912648b92c6e77565'
NATIVE_BUILD_SHA256 = '5391b1079244a0b1ae215a6b2d9d766e65e335a3503150ce06f45d25965ea0b1'
BOARD = 'board/uniview/oet213h/reproducible/'
PATCH = 'tools/firmware/patches/sc2310-linear24/0005-hi3516cv500-sys-config-sc2310-empty-token.patch'
PATCH_SHA256 = '67cbe4cc8006f1232163780dc67afbded9dd6190b8f057168f67f97c9cc26033'
RECOVERED = tuple(BOARD + name for name in (
    'kernel.config', 'kernel.patch', 'ram-boot.dtsi', 'busybox.config', 'fb/Makefile')) + (
    'kernel/oet_fb.c', 'kernel/oet_boot_logo.h', 'kernel/oet_isp_i2c.c', 'kernel/oet_isp_i2c_batch.h')
ADAPTER_SOURCES = tuple('package/oet-hwd/' + name for name in (
    'sensor_native_id.c', 'camera_settings.h', 'mipi_native_rx.h', 'vi_native_capture.h',
    'isp_native_capture.h', 'sc2310_ae.h', 'sc2310_ccm.h', 'nv21_patch.h',
    'fb_native_preview.h', 'tde_nv21.h', 'vpss_native_preview.h', 'jpeg_nv21.h',
    'audio_capture.c', 'audio_encode.c', 'venc_native_capture.h', 'video_decode.c',
    'video_mux.c', 'video_nv21.c', 'video_present.h', 'video_tde.h', 'video_fb.h',
    'video_audio.h', 'speaker_gpio.h')) + tuple('package/oet-preview/' + name for name in (
    'oet_preview.c', 'oet_preview.h', 'oet_preview_rotate.h', 'oet_countdown.h',
    'oet_print_format.h', 'oet_metering.h'))
PACKAGES = ('oet-s543-platform', 'oet-s543-media', 'oet-s543-isp')
LIVE = {
    'tools/firmware/prepare_s543_media.py': 'tools/firmware/prepare_s543_media.py',
    'tools/firmware/prepare_s543_isp.py': 'tools/firmware/prepare_s543_isp.py',
    'buildroot-external/package/oet-s543-platform/busybox-s543.config':
        'br-ext-oet213h/package/oet-s543-platform/busybox-s543.config',
}
for package in PACKAGES:
    for name in ('Config.in', package + '.mk'):
        LIVE['buildroot-external/package/' + package + '/' + name] = (
            'br-ext-oet213h/package/' + package + '/' + name)
ARCHIVES = {
    'buildroot': {'sha256': 'b304ad0a2f4e6b061d8258a2e69de9bafc7d88a53d6cd364b83814d0a1961e7f',
        'archive_first': 'buildroot-c9620ac37e658d177821be85b4c9484e71e19710',
        'filename': 'buildroot-c9620ac37e658d177821be85b4c9484e71e19710.tar.gz'},
    'linux': {'sha256': '21769674b872568295612836475e32c642d2c941f05a3219023896505a091837',
        'archive_first': 'linux-hisilicon-hi3516cv500', 'filename': 'hisilicon-hi3516cv500.tar.gz'},
    'openhisilicon': {'sha256': '7032754c1ff262793ff15a92722dafa5c19e7aafcd34bf21fd97a10e000d55c6',
        'archive_first': 'openhisilicon-916e7677546120a275cad09a578df35f419293be',
        'filename': 'hisilicon-opensdk-916e7677546120a275cad09a578df35f419293be.tar.gz'},
    'toolchain': {'sha256': '8992c02939f46576d91f05942e9bda73fe578eaa729a075f166ef33f9a8990b1',
        'archive_first': 'arm-openipc-linux-gnueabi_sdk-buildroot', 'filename': 'toolchain.hisilicon-hi3516cv500.tgz'},
    'busybox': {'sha256': 'b8cc24c9574d809e7279c3be349795c5d5ceb6fdf19ca709f80cde50e47de314',
        'archive_first': 'busybox-1.36.1', 'filename': 'busybox-1.36.1.tar.bz2'},
}
OPENIPC_REVISION = 'bc04f303044036041662aa02b0dddf201cb3499c'


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def canonical(value, *, exists=True):
    path = Path(value)
    # Only what breaks Buildroot (whitespace, `:`) or the Makefiles and shell the path lands in.
    if (not path.is_absolute() or '..' in path.parts or path.is_symlink()
            or re.search(r'[\s:\'"$`\\;&|<>*?()\[\]{}]', str(path))
            or path.resolve(strict=exists) != path):
        raise ValueError('Require canonical absolute local paths without symlinks or shell syntax')
    return path


def regular(path):
    path = canonical(path)
    if not stat.S_ISREG(path.lstat().st_mode):
        raise ValueError('Require a regular source file: ' + str(path))
    return path


def checked(path, sha):
    if not re.fullmatch('[0-9a-f]{64}', sha) or digest(regular(path)) != sha:
        raise ValueError('Platform source/archive hash differs: ' + str(path))
    return path


def unique(pairs):
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError('Duplicate JSON key: ' + name)
        result[name] = value
    return result


def read_json(path):
    return json.loads(regular(path).read_text(), object_pairs_hook=unique)


def relative(name):
    path = Path(name)
    if (not isinstance(name, str) or not name or path.is_absolute() or '..' in path.parts
            or path.as_posix() != name or not re.fullmatch('[A-Za-z0-9_./-]+', name)):
        raise ValueError('Unsafe relative platform input')
    return path


def fresh(path):
    canonical(path, exists=False)
    if os.path.lexists(path):
        raise FileExistsError(path)


def copy_new(source, target, expected, mode=0o644):
    checked(source, expected)
    target.parent.mkdir(parents=True, exist_ok=True)
    with source.open('rb') as src, target.open('xb') as dst:
        while data := src.read(1024 * 1024):
            dst.write(data)
        os.fchmod(dst.fileno(), mode)
    checked(target, expected)


def archive_arguments(values):
    result = {}
    for value in values:
        key, separator, path = value.partition('=')
        if not separator or key not in ARCHIVES or key in result:
            raise ValueError('Use one --archive NAME=/absolute/file for each known archive')
        result[key] = canonical(Path(path))
    return result


def import_platform(reference, sources, archives, *, cache_archives=False, execute=False):
    reference, sources = canonical(reference), canonical(sources)
    bundle = read_json(checked(reference / 'tools/firmware/s543-source-recovery.json', BUNDLE_SHA256))
    proof_dir = reference / 'build/s543-native-buildroot-repro-fixed-a'
    configuration = read_json(checked(proof_dir / 'configuration.json', NATIVE_CONFIGURATION_SHA256))
    native_build = read_json(checked(proof_dir / 'build.json', NATIVE_BUILD_SHA256))
    copies = {}
    for name in RECOVERED:
        copies[INPUTS / name] = (checked(sources / name, bundle['files'][name]), bundle['files'][name])
    for name in ADAPTER_SOURCES:
        copies[INPUTS / 'reference' / name] = (checked(sources / name, bundle['files'][name]), bundle['files'][name])
    for name, destination in LIVE.items():
        sha = configuration['local_input_hashes'][name]
        copies[ROOT / destination] = (checked(reference / name, sha), sha)
    copies[INPUTS / PATCH] = (checked(reference / PATCH, PATCH_SHA256), PATCH_SHA256)
    if set(archives) - set(ARCHIVES) or cache_archives and set(archives) != set(ARCHIVES):
        raise ValueError('Caching requires the exact five explicitly supplied archive names')
    archive_lock = {}
    for name, entry in ARCHIVES.items():
        if name in archives:
            checked(archives[name], entry['sha256'])
        target = CACHE / entry['filename']
        archive_lock[name] = {**entry, 'path': target.relative_to(ROOT).as_posix() if cache_archives else None}
        if cache_archives:
            copies[target] = (archives[name], entry['sha256'])
    host_archives = {}
    for name, entry in native_build.get('cached_sources', {}).items():
        if entry.get('provenance') != 'offline-cache':
            continue
        path = relative(name)
        if len(path.parts) != 2 or not path.name.endswith(('.tar.gz', '.tar.bz2', '.tar.xz', '.cpio.gz')):
            raise ValueError('Native offline host-cache entry is not a bounded source archive')
        target = CACHE / 'host' / path
        host_archives[name] = {'path': target.relative_to(ROOT).as_posix() if cache_archives else None,
            'sha256': entry['sha256'], 'provenance': 'qualified-native-offline-cache'}
        if cache_archives:
            copies[target] = (checked(Path(entry['source']), entry['sha256']), entry['sha256'])
    for target in (*copies, LOCK, INPUTS):
        fresh(target)
    if cache_archives:
        fresh(CACHE)
    files = {path.relative_to(ROOT).as_posix(): sha for path, (_, sha) in copies.items()
             if not path.is_relative_to(CACHE)}
    report = {'schema': 1, 'scope': 'PLATFORM_SOURCE_IMPORT_WITH_EXPLICIT_ARCHIVE_CACHE_NOT_FIRMWARE',
        'status': 'platform_import_plan_no_writes', 'files': files, 'archives': archive_lock,
        'host_archives': host_archives,
        'inputs': INPUTS.relative_to(ROOT).as_posix(), 'openipc_revision': OPENIPC_REVISION,
        'source_categories': {'native_platform': list(RECOVERED),
            'media_adapter_references_not_installed': list(ADAPTER_SOURCES)},
        'hardware': {'soc': 'Hi3516CV500', 'framebuffer': '/dev/fb1', 'pixel_format': 'ARGB1555',
            'width': 600, 'height': 1024, 'touch': '/dev/input/event0', 'sensor_clock_mhz': 27},
        'provenance': {'recovered_bundle_sha256': BUNDLE_SHA256,
            'qualified_native_configuration_sha256': NATIVE_CONFIGURATION_SHA256,
            'qualified_native_build_sha256': NATIVE_BUILD_SHA256,
            'importer_sha256': digest(Path(__file__).resolve())},
        'photobooth_required_after_import': False, 'applications_imported': False,
        'startup_imported': False, 'private_inputs_imported': False, 'prebuilt_programs_or_modules_installed': False,
        'archive_cache_contains_binary_toolchain_and_media_objects': cache_archives,
        'complete_firmware': False, 'board_validated': False, 'source_closure_complete': False}
    if not execute:
        return report
    for target, (source, sha) in copies.items():
        copy_new(source, target, sha)
    report['status'] = 'platform_sources_imported_not_built'
    LOCK.parent.mkdir(parents=True, exist_ok=True)
    with LOCK.open('x') as stream:
        json.dump(report, stream, indent=2)
        stream.write('\n')
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--reference', type=Path, required=True)
    parser.add_argument('--sources', type=Path, required=True)
    parser.add_argument('--destination', type=Path, default=ROOT)
    parser.add_argument('--archive', action='append', default=[], metavar='NAME=PATH')
    parser.add_argument('--cache-archives', action='store_true')
    parser.add_argument('--execute', action='store_true')
    args = parser.parse_args()
    if canonical(args.destination) != ROOT:
        parser.error('Destination must be this OS repository; existing board/kernel files are never replaced')
    print(json.dumps(import_platform(args.reference, args.sources, archive_arguments(args.archive),
        cache_archives=args.cache_archives, execute=args.execute), indent=2))


if __name__ == '__main__':
    main()
