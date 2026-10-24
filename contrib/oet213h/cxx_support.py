#!/usr/bin/env python3
"""Plan by default; supplement the unchanged accepted CV500 SDK with C++ headers.

Execute extracts only pinned C++ headers into fresh OS/build output and compiles
one bounded smoke object. Never execute ARM code, download, install or access devices.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import signal
import stat
import struct
import subprocess
import sys
import tarfile
import types

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[2]
PROVIDER = ROOT/'contrib/oet213h/sdk.py'
PROVIDER_SHA256 = '89f13f08a97acf34a6bb2def33129e4a0f37d9fcd44ab90259c7b062b9bd33cb'
SDK_PAYLOAD_SHA256 = '3667351345ec34cf6ea775012fdc77c6f82ea8711e5e61c68995c173004efe7c'
ARCHIVE_SHA256 = '8992c02939f46576d91f05942e9bda73fe578eaa729a075f166ef33f9a8990b1'
TUPLE = 'arm-openipc-linux-gnueabi'
CONTRACT = 'OET213H_CV500_CXX_SUPPORT_V1'
COMPILER = TUPLE+'-g++'
HEADER_ROOT = 'include/c++/13.3.0'
ARCHIVE_PREFIX = TUPLE+'_sdk-buildroot/'+TUPLE+'/'+HEADER_ROOT
REQUIRED_HEADERS = ('vector', 'optional', TUPLE+'/bits/c++config.h', 'backward/backward_warning.h')
WRAPPER = b'''#!/bin/sh
set -eu
support_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
sdk_root=${OET213H_CXX_SDK_ROOT:?Require explicitly validated SDK root}
sdk_root=$(CDPATH= cd -- "$sdk_root" && pwd -P)
unset GCC_EXEC_PREFIX COMPILER_PATH LIBRARY_PATH CPATH C_INCLUDE_PATH CPLUS_INCLUDE_PATH
LD_LIBRARY_PATH="$sdk_root/toolchain/lib"
export LD_LIBRARY_PATH
exec "$sdk_root/toolchain/bin/arm-openipc-linux-gnueabi-g++.br_real" \
    -mfloat-abi=soft \
    --sysroot="$sdk_root/toolchain/arm-openipc-linux-gnueabi/sysroot" \
    -B"$sdk_root/toolchain/arm-openipc-linux-gnueabi/bin/" \
    -B"$sdk_root/toolchain/libexec/gcc/arm-openipc-linux-gnueabi/13.3.0/" \
    -B"$sdk_root/toolchain/lib/gcc/arm-openipc-linux-gnueabi/13.3.0/" \
    -nostdinc++ \
    -isystem "$support_root/include/c++/13.3.0" \
    -isystem "$support_root/include/c++/13.3.0/arm-openipc-linux-gnueabi" \
    -isystem "$support_root/include/c++/13.3.0/backward" "$@"
'''
SMOKE = b'''#include <vector>
#include <optional>
std::optional<int> cxx_smoke(bool choose) {
    std::vector<int> values{1, 2, 3};
    return choose ? std::optional<int>(values.at(1)) : std::nullopt;
}
'''
LIMIT = ('Header supplement and compile-only smoke, not a new SDK or source-built toolchain. '
         'Accepted SDK/toolchain/sysroot and C++ headers are binary-distribution imports. '
         'Embedded header license notices are inventoried; complete GCC/runtime license and source closure remain open. '
         'No ARM/QEMU execution, firmware, runtime, model, media, hardware or release qualification.')


def digest(path):
    with Path(path).open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def regular(path):
    path = Path(path)
    if (not path.is_absolute() or '..' in path.parts or path.resolve(strict=True) != path
            or not re.fullmatch(r'/[A-Za-z0-9_./+-]+', str(path))):
        raise ValueError('Require canonical absolute local file')
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
            or info.st_uid not in (0, os.geteuid()) or info.st_mode & 0o022):
        raise ValueError('Unsafe input type, owner, links or mode')
    return path


def checked(path, pin):
    path = regular(path)
    if not re.fullmatch('[0-9a-f]{64}', pin or '') or digest(path) != pin:
        raise ValueError('Explicit source/archive/report hash differs')
    return path


def load_sdk():
    data = checked(PROVIDER, PROVIDER_SHA256).read_bytes()
    if hashlib.sha256(data).hexdigest() != PROVIDER_SHA256:
        raise ValueError('SDK provider changed before execution')
    module = types.ModuleType('cxx_support_accepted_sdk')
    module.__file__ = str(PROVIDER)
    exec(compile(data, str(PROVIDER), 'exec', dont_inherit=True), module.__dict__)
    return module


def output_path(sdk, path, *, fresh=False):
    path = sdk.canonical(path, exists=not fresh)
    if (path.parent != ROOT/'build' or
            not re.fullmatch('oet213h-cxx-support-[A-Za-z0-9][A-Za-z0-9_.-]{0,63}', path.name)):
        raise ValueError('Require immediate OS/build/oet213h-cxx-support-<label> output')
    if fresh and os.path.lexists(path): raise ValueError('Output exists; never overwrite or repair it')
    return path


def sdk_inputs(sdk, sdk_root):
    checked(PROVIDER, PROVIDER_SHA256)
    validated = sdk.validate_sdk(sdk_root)
    if validated['payload_inventory_sha256'] != SDK_PAYLOAD_SHA256:
        raise ValueError('Independently accepted SDK payload differs')
    for name in ('bin/'+TUPLE+'-g++.br_real', 'libexec/gcc/'+TUPLE+'/13.3.0/cc1plus',
                 TUPLE+'/bin/as', TUPLE+'/bin/ld'):
        path = regular(sdk_root/'toolchain'/name)
        if str(path) not in validated['toolchain_files'] or not path.stat().st_mode & 0o111:
            raise ValueError('Accepted C++ tool absent')
    return validated


def check_inputs(sdk, sdk_root, inputs, tools):
    validated = sdk_inputs(sdk, sdk_root)
    expected = {name: pin for name, pin in inputs.items() if Path(name).is_relative_to(sdk_root)}
    if expected != validated['watched_files']:
        raise ValueError('SDK watched input inventory differs')
    for collection in (inputs, tools):
        for name, pin in collection.items():
            path = Path(name)
            if not path.is_relative_to(sdk_root):
                checked(path, pin)
                continue
            # The pinned SDK owns its Unicode/module filenames; retain metadata checks here.
            if validated['watched_files'].get(name) != pin:
                raise ValueError('SDK watched input/tool hash differs')
            path = sdk.canonical(path)
            info = path.lstat()
            if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                    or info.st_uid not in (0, os.geteuid()) or info.st_mode & 0o022):
                raise ValueError('Unsafe SDK input type, owner, links or mode')
    return validated


def archive_plan(sdk, path):
    entries, headers, seen = {}, {}, set()
    ancestors = {str(parent) for parent in PurePosixPath(ARCHIVE_PREFIX).parents if str(parent) != '.'}
    notices = {}
    with tarfile.open(path, 'r:*') as archive:
        for member in archive:
            name = sdk.archive_name(member.name)
            if name == TUPLE+'_sdk-buildroot':
                # The pinned archive repeats this directory-only outer root; it is never extracted.
                if not member.isdir(): raise ValueError('Toolchain outer root is not a directory')
                continue
            if name in seen: raise ValueError('Duplicate toolchain archive member')
            seen.add(name)
            if not name.startswith(TUPLE+'_sdk-buildroot/') and name != TUPLE+'_sdk-buildroot':
                raise ValueError('Unexpected toolchain archive root')
            if name in ancestors and not member.isdir():
                raise ValueError('Unsafe archive header-tree ancestor')
            if name != ARCHIVE_PREFIX and not name.startswith(ARCHIVE_PREFIX+'/'): continue
            relative = HEADER_ROOT+name[len(ARCHIVE_PREFIX):]
            # The pinned header tree has no links; reject even contained links rather than follow them.
            if not (member.isdir() or member.isfile()) or member.mode != (0o755 if member.isdir() else 0o644):
                raise ValueError('Selected C++ member type/link/mode differs')
            entries[relative] = member
            if member.isfile():
                with archive.extractfile(member) as stream: data = stream.read()
                headers[relative] = {'type': 'file', 'mode': 0o644, 'sha256': hashlib.sha256(data).hexdigest()}
                if relative in (HEADER_ROOT+'/vector', HEADER_ROOT+'/optional'):
                    if b'GNU General Public License' not in data or b'GCC Runtime Library Exception' not in data:
                        raise ValueError('Expected embedded header license notice absent')
                    notices[relative] = headers[relative]['sha256']
            else:
                headers[relative] = {'type': 'directory', 'mode': 0o755}
        for name in entries:
            for parent in PurePosixPath(name).parents:
                if str(parent) in entries and not entries[str(parent)].isdir():
                    raise ValueError('Header member has non-directory archive parent')
                if str(parent) != '.': headers.setdefault(str(parent), {'type': 'directory', 'mode': 0o755})
    if any(HEADER_ROOT+'/'+name not in headers or headers[HEADER_ROOT+'/'+name]['type'] != 'file'
           for name in REQUIRED_HEADERS) or len(notices) != 2:
        raise ValueError('Required C++ capability/header inventory is missing')
    return entries, headers, notices


def inventory(sdk, root):
    if os.path.lexists(root/'sdk.json'):
        raise ValueError('Unexpected SDK manifest in C++ supplement')
    actual = sdk.inventory(root)
    actual.pop('cxx-support.json', None)
    if any(item['type'] == 'symlink' for item in actual.values()):
        raise ValueError('Support output must contain no links')
    for name, item in actual.items():
        if item['type'] == 'file': regular(root/name)
    return actual


def commands(output, readelf):
    return [{'name': 'compile-smoke', 'argv': [str(output/'bin'/COMPILER), '-std=c++17', '-O0',
        '-mcpu=cortex-a7', '-mfloat-abi=soft', '-fPIC', '-ffile-prefix-map='+str(output)+'=.',
        '-c', str(output/'smoke.cpp'), '-o', str(output/'smoke.o')], 'cwd': str(output), 'timeout_seconds': 60},
        {'name': 'readelf-smoke', 'argv': [str(readelf), '-h', '-A', str(output/'smoke.o')],
         'cwd': str(output), 'timeout_seconds': 20}]


def run_command(command, env):
    process = subprocess.Popen(command['argv'], cwd=command['cwd'], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, text=True, start_new_session=True)
    try:
        text, _ = process.communicate(timeout=command['timeout_seconds'])
    except BaseException as error:
        # A compiler can have cc1plus/as descendants; only this newly owned group is disposable.
        try: os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        try:
            text, _ = process.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            process.stdout.close()
            process.wait(timeout=5)
            raise
        if isinstance(error, subprocess.TimeoutExpired): error.output = text
        raise
    if process.returncode:
        raise subprocess.CalledProcessError(process.returncode, command['argv'], output=text)
    return text


def smoke_metadata(path, readelf_text):
    data = regular(path).read_bytes()
    if (len(data) < 52 or data[:7] != b'\x7fELF\x01\x01\x01'
            or struct.unpack_from('<HH', data, 16) != (1, 40)
            or struct.unpack_from('<I', data, 36)[0] & 0xff000400 != 0x05000000
            or 'Tag_ABI_VFP_args: VFP registers' in readelf_text
            or 'Version5 EABI' not in readelf_text or 'Machine:' not in readelf_text or 'ARM' not in readelf_text):
        raise ValueError('Smoke must be ARM ELF32 EABI5 base-PCS object')
    return {'kind': 'ARM_ELF32_LSB_EABI5_relocatable_object', 'arm_eabi5_base_pcs': True,
            'sha256': digest(path), 'executed': False}


def unique(pairs):
    result = {}
    for name, value in pairs:
        if name in result: raise ValueError('Duplicate receipt JSON key')
        result[name] = value
    return result


def validate_support(output, report_sha256, sdk_root):
    """Receipt paths retain build provenance; compiler follows the validated current root."""
    sdk = load_sdk(); output = output_path(sdk, output); sdk_root = sdk.sdk_path(sdk_root)
    report_path = checked(output/'cxx-support.json', report_sha256)
    report = json.loads(report_path.read_text(), object_pairs_hook=unique)
    validated = sdk_inputs(sdk, sdk_root)
    if (report.get('schema') != 1 or report.get('contract') != CONTRACT
            or report.get('status') != 'cxx_support_prepared_not_target_executed'
            or report.get('provider_sha256') != digest(Path(__file__))
            or report.get('sdk_provider_sha256') != PROVIDER_SHA256
            or report.get('sdk_payload_inventory_sha256') != SDK_PAYLOAD_SHA256
            or report.get('archive_sha256') != ARCHIVE_SHA256
            or report.get('compiler_wrapper_sha256') != hashlib.sha256(WRAPPER).hexdigest()
            or any(report.get(flag) is not True for flag in ('commands_run', 'inputs_unchanged'))
            or any(report.get(flag) is not False for flag in
                ('source_closure_complete', 'license_closure_complete', 'target_executed', 'board_validated'))):
        raise ValueError('C++ support receipt/provider/SDK contract differs')
    actual = inventory(sdk, output)
    headers = {name: entry for name, entry in actual.items() if name == 'include' or name.startswith('include/')}
    if (actual != report.get('inventory') or sdk.checksum(actual) != report.get('payload_inventory_sha256')
            or headers != report.get('header_inventory') or sdk.checksum(headers) != report.get('header_inventory_sha256')
            or (output/'bin'/COMPILER).read_bytes() != WRAPPER
            or (output/'smoke.cpp').read_bytes() != SMOKE
            or stat.S_IMODE(output.stat().st_mode) != 0o755):
        raise ValueError('C++ support payload drift')
    validated = check_inputs(sdk, sdk_root, report['input_hashes'], report['tool_hashes'])
    metadata = smoke_metadata(output/'smoke.o', (output/'readelf-smoke.log').read_text())
    if metadata != report.get('smoke_object'): raise ValueError('C++ smoke metadata differs')
    inputs = dict(report['input_hashes']) | validated['watched_files'] | {str(report_path): report_sha256}
    inputs.update({str(output/name): entry['sha256'] for name, entry in actual.items() if entry['type'] == 'file'})
    return {'contract': CONTRACT, 'compiler': str(output/'bin'/COMPILER),
        'build_output': report['output'], 'current_output': str(output),
        'environment': {'OET213H_CXX_SDK_ROOT': str(sdk_root)},
        'sdk_payload_inventory_sha256': SDK_PAYLOAD_SHA256,
        'header_inventory_sha256': report['header_inventory_sha256'],
        'payload_inventory_sha256': report['payload_inventory_sha256'], 'input_hashes': inputs,
        'tool_hashes': report['tool_hashes'], 'source_closure_complete': False, 'limit': LIMIT}


def prepare(archive, sdk_root, output, *, execute=False):
    sdk = load_sdk(); output = output_path(sdk, output, fresh=True); sdk_root = sdk.sdk_path(sdk_root)
    validated = sdk_inputs(sdk, sdk_root)
    archive = checked(archive, ARCHIVE_SHA256)
    if not archive.is_relative_to(ROOT/'build'): raise ValueError('Require an OS-owned archive under build/')
    entries, headers, notices = archive_plan(sdk, archive)
    readelf = regular(Path('/usr/bin/readelf').resolve(strict=True))
    if not readelf.stat().st_mode & 0o111: raise ValueError('Host readelf is not executable')
    inputs = {str(PROVIDER): PROVIDER_SHA256, str(Path(__file__)): digest(Path(__file__)),
              str(archive): ARCHIVE_SHA256} | validated['watched_files']
    tools = {str(sdk_root/'toolchain'/name): validated['toolchain_files'][str(sdk_root/'toolchain'/name)]['sha256']
             for name in ('bin/'+TUPLE+'-g++.br_real', 'libexec/gcc/'+TUPLE+'/13.3.0/cc1plus',
                          TUPLE+'/bin/as', TUPLE+'/bin/ld')} | {str(readelf): digest(readelf)}
    result = {'schema': 1, 'contract': CONTRACT, 'status': 'cxx_support_plan_no_writes', 'output': str(output),
        'provider_sha256': digest(Path(__file__)), 'sdk_provider_sha256': PROVIDER_SHA256,
        'sdk_payload_inventory_sha256': SDK_PAYLOAD_SHA256, 'archive_sha256': ARCHIVE_SHA256,
        'archive_provenance': str(archive), 'input_hashes': inputs, 'tool_hashes': tools,
        'selected_regular_headers': sum(entry['type'] == 'file' for entry in headers.values()),
        'header_inventory': headers, 'header_inventory_sha256': sdk.checksum(headers),
        'compiler': str(output/'bin'/COMPILER), 'compiler_wrapper_sha256': hashlib.sha256(WRAPPER).hexdigest(),
        'required_environment': {'OET213H_CXX_SDK_ROOT': str(sdk_root)},
        'commands': commands(output, readelf), 'commands_run': False, 'inputs_unchanged': False,
        'license_notices': notices, 'license_closure_complete': False,
        'binary_distribution_imports': ['accepted GCC13.3/toolchain/sysroot', 'GCC13.3 C++ headers'],
        'source_closure_complete': False, 'target_executed': False, 'board_validated': False,
        'device_accessed': False, 'network_accessed': False, 'services_started': False, 'limit': LIMIT}
    check_inputs(sdk, sdk_root, inputs, tools)
    if not execute: return result
    previous = os.umask(0o077)
    try:
        sdk.extract_archive(archive, output, entries)
        if inventory(sdk, output) != headers: raise ValueError('Extracted header inventory differs')
        (output/'bin').mkdir(mode=0o755)
        for name, data, mode in (('bin/'+COMPILER, WRAPPER, 0o755), ('smoke.cpp', SMOKE, 0o644)):
            with (output/name).open('xb') as stream:
                stream.write(data); os.fchmod(stream.fileno(), mode)
        for name in ('home', 'tmp'): (output/name).mkdir(mode=0o700)
        env = {'PATH': '/usr/bin:/bin', 'HOME': str(output/'home'), 'TMPDIR': str(output/'tmp'),
            'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC', 'SOURCE_DATE_EPOCH': '0', 'CCACHE_DISABLE': '1',
            'OET213H_CXX_SDK_ROOT': str(sdk_root)}
        for command in result['commands']:
            check_inputs(sdk, sdk_root, inputs, tools)
            try:
                text = run_command(command, env)
            except subprocess.SubprocessError as error:
                text = getattr(error, 'output', '') or ''
                if isinstance(text, bytes): text = text.decode('utf-8', errors='replace')
                with (output/(command['name']+'.log')).open('x') as stream: stream.write(text)
                raise
            with (output/(command['name']+'.log')).open('x') as stream: stream.write(text)
            check_inputs(sdk, sdk_root, inputs, tools)
        result.update(status='cxx_support_prepared_not_target_executed', commands_run=True,
            inputs_unchanged=True, smoke_object=smoke_metadata(output/'smoke.o', (output/'readelf-smoke.log').read_text()))
        result['inventory'] = inventory(sdk, output)
        current_headers = {name: entry for name, entry in result['inventory'].items()
                           if name == 'include' or name.startswith('include/')}
        expected = set(headers) | {'bin', 'bin/'+COMPILER, 'home', 'tmp', 'smoke.cpp', 'smoke.o',
                                   'compile-smoke.log', 'readelf-smoke.log'}
        if current_headers != headers or set(result['inventory']) != expected:
            raise ValueError('C++ stage changed or acquired unexpected compiler output')
        result['payload_inventory_sha256'] = sdk.checksum(result['inventory'])
        with (output/'cxx-support.json').open('x') as stream:
            json.dump(result, stream, sort_keys=True, indent=2); stream.write('\n')
        validate_support(output, digest(output/'cxx-support.json'), sdk_root)
        return result
    finally:
        os.umask(previous)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--toolchain-archive', type=Path, required=True)
    parser.add_argument('--sdk', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--execute', action='store_true')
    args = parser.parse_args()
    try:
        print(json.dumps(prepare(args.toolchain_archive, args.sdk, args.output, execute=args.execute), sort_keys=True, indent=2))
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, subprocess.SubprocessError) as error:
        parser.exit(1, 'C++ support refused ('+type(error).__name__+'); partial output retained\n')


if __name__ == '__main__':
    main()
