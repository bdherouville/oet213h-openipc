"""Offline synthetic C++ supplement fixtures; never run an imported compiler."""
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import types
import unittest
from unittest.mock import patch

import cxx_support as c


def sha(data):
    return hashlib.sha256(data).hexdigest()


class CxxSupport(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name).resolve()
        self.root = self.base/'os'
        self.root.mkdir()
        self.sdk_root = self.root/'output-oet213h-sdk-fixture'
        self.sdk_root.mkdir()
        self.output = self.root/'build/oet213h-cxx-support-fixture'
        self.output.parent.mkdir()
        self.archive = self.root/'build/toolchain.tgz'
        self.file(self.root/'contrib/oet213h/sdk.py', c.PROVIDER.read_bytes())
        for name in ('bin/'+c.TUPLE+'-g++.br_real',
                     'libexec/gcc/'+c.TUPLE+'/13.3.0/cc1plus', c.TUPLE+'/bin/as', c.TUPLE+'/bin/ld'):
            self.file(self.sdk_root/'toolchain'/name, b'never execute imported tool', 0o755)
        self.file(self.sdk_root/'sdk.json', b'fixture SDK receipt')
        self.sdk_snapshot = self.snapshot(self.sdk_root)
        self.provider = c.load_sdk()
        self.addCleanup(patch.stopall)
        patch.object(c, 'ROOT', self.root).start()
        patch.object(c, 'PROVIDER', self.root/'contrib/oet213h/sdk.py').start()
        patch.object(c, 'load_sdk', return_value=self.provider).start()
        patch.object(self.provider, 'ROOT', self.root).start()
        patch.object(self.provider, 'validate_sdk', side_effect=self.validate_sdk).start()
        self.write_archive()
        self.calls = []
        self.real_command = c.run_command
        patch.object(c, 'run_command', side_effect=self.fake_command).start()

    @staticmethod
    def file(path, data, mode=0o644):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        path.chmod(mode)
        return path

    @staticmethod
    def snapshot(root):
        return {str(path): (sha(path.read_bytes()), path.stat().st_mode & 0o777)
                for path in root.rglob('*') if path.is_file()}

    def validate_sdk(self, root):
        self.assertEqual(root, self.sdk_root)
        if self.snapshot(root) != self.sdk_snapshot:
            raise ValueError('SDK payload drift')
        return {'payload_inventory_sha256': c.SDK_PAYLOAD_SHA256,
                'watched_files': {name: item[0] for name, item in self.sdk_snapshot.items()},
                'toolchain_files': {name: {'sha256': item[0]} for name, item in self.sdk_snapshot.items()}}

    def write_archive(self, extra=(), omit=()):
        self.members = [(c.ARCHIVE_PREFIX+'/'+name,
            b'// GNU General Public License\n// GCC Runtime Library Exception, version 3.1\n'+name.encode(),
            0o644) for name in c.REQUIRED_HEADERS if name not in omit]
        self.members += [('arm-openipc-linux-gnueabi_sdk-buildroot/bin/unrelated', b'omitted', 0o755)]
        self.members += list(extra)
        with tarfile.open(self.archive, 'w:gz') as archive:
            for name, data, mode in self.members:
                member = tarfile.TarInfo(name); member.mode = mode
                if isinstance(data, tuple):
                    member.type, member.linkname = data
                    archive.addfile(member)
                else:
                    member.size = len(data)
                    archive.addfile(member, io.BytesIO(data))
        patch.object(c, 'ARCHIVE_SHA256', sha(self.archive.read_bytes())).start()

    def fake_command(self, command, env):
        self.calls.append(command)
        if command['name'] == 'compile-smoke':
            header = bytearray(52)
            header[:7] = b'\x7fELF\x01\x01\x01'
            struct.pack_into('<HHI', header, 16, 1, 40, 1)
            struct.pack_into('<I', header, 36, 0x05000000)
            self.file(self.output/'smoke.o', header)
            return ''
        return 'ELF32\nMachine: ARM\nFlags: 0x5000000, Version5 EABI\n'

    def prepare(self):
        return c.prepare(self.archive, self.sdk_root, self.output, execute=True)

    def test_missing_cpp_capability_has_supplement_plan_without_writes_or_commands(self):
        self.assertFalse((self.sdk_root/'toolchain'/c.TUPLE/'include/c++/13.3.0/vector').exists())
        before = self.snapshot(self.root)
        result = c.prepare(self.archive, self.sdk_root, self.output)
        self.assertEqual(result['status'], 'cxx_support_plan_no_writes')
        self.assertEqual(result['selected_regular_headers'], len(c.REQUIRED_HEADERS))
        self.assertEqual(result['sdk_payload_inventory_sha256'], c.SDK_PAYLOAD_SHA256)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.calls, [])
        self.assertEqual(self.snapshot(self.root), before)

    def test_prepare_and_validator_bind_receipt_headers_wrapper_sdk_and_sources(self):
        result = self.prepare()
        pin = sha((self.output/'cxx-support.json').read_bytes())
        validated = c.validate_support(self.output, pin, self.sdk_root)
        self.assertEqual(result['status'], 'cxx_support_prepared_not_target_executed')
        self.assertEqual(validated['compiler'], str(self.output/'bin'/c.COMPILER))
        self.assertEqual(validated['sdk_payload_inventory_sha256'], c.SDK_PAYLOAD_SHA256)
        self.assertIn(str(self.output/'include/c++/13.3.0/vector'), validated['input_hashes'])
        self.assertIn(str(self.output/'cxx-support.json'), validated['input_hashes'])
        self.assertFalse(result['source_closure_complete'])
        self.assertFalse(result['target_executed'])
        self.assertFalse(result['license_closure_complete'])
        self.assertEqual([row['name'] for row in self.calls], ['compile-smoke', 'readelf-smoke'])
        self.assertEqual(self.snapshot(self.sdk_root), self.sdk_snapshot)
        self.assertEqual((self.output/'bin').stat().st_mode & 0o777, 0o700)

    def test_accepted_sdk_go_module_and_unicode_names_reach_fake_compile_and_validation(self):
        names = ('go/src/cmd/go/testdata/mod/rsc.io_!c!g!o_v1.0.0.txt',
                 'go/src/cmd/go/testdata/mod/rsc.io_!q!u!o!t!e_v1.5.2.txt',
                 'go/src/cmd/go/testdata/mod/rsc.io_!q!u!o!t!e_v1.5.3-!p!r!e.txt',
                 'go/test/fixedbugs/issue27836.dir/Þfoo.go',
                 'go/test/fixedbugs/issue27836.dir/Þmain.go')
        for name in names:
            self.file(self.sdk_root/name, b'test-owned SDK watched input')
        self.sdk_snapshot = self.snapshot(self.sdk_root)
        result = self.prepare()
        self.assertEqual(result['status'], 'cxx_support_prepared_not_target_executed')
        c.validate_support(self.output, sha((self.output/'cxx-support.json').read_bytes()), self.sdk_root)
        self.assertEqual([row['name'] for row in self.calls], ['compile-smoke', 'readelf-smoke'])

    def test_sdk_watched_map_cannot_omit_add_or_substitute_an_input_hash(self):
        plan = c.prepare(self.archive, self.sdk_root, self.output)
        original = plan['input_hashes']
        name = str(self.sdk_root/'sdk.json')
        for changed in ({key: pin for key, pin in original.items() if key != name},
                        original | {str(self.sdk_root/'missing'): '0'*64},
                        original | {name: '0'*64}):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                c.check_inputs(self.provider, self.sdk_root, changed, plan['tool_hashes'])
        self.assertEqual(self.calls, [])

    def test_sdk_content_missing_added_mode_symlink_and_hardlink_drift_are_refused(self):
        plan = c.prepare(self.archive, self.sdk_root, self.output)
        target = self.sdk_root/'sdk.json'
        original = target.read_bytes()
        external = self.file(self.base/'outside', original)
        for fault in ('content', 'missing', 'added', 'mode', 'symlink', 'hardlink'):
            with self.subTest(fault=fault):
                extra = None
                if fault == 'content': target.write_bytes(b'changed')
                elif fault == 'missing': target.unlink()
                elif fault == 'added': extra = self.file(self.sdk_root/'new-input', b'new')
                elif fault == 'mode': target.chmod(0o666)
                else:
                    target.unlink()
                    if fault == 'symlink': target.symlink_to(external)
                    else: os.link(external, target)
                with self.assertRaises(ValueError):
                    c.check_inputs(self.provider, self.sdk_root, plan['input_hashes'], plan['tool_hashes'])
                if extra: extra.unlink()
                if target.exists() or target.is_symlink(): target.unlink()
                self.file(target, original)
        self.assertEqual(self.calls, [])

    def test_sdk_filename_exception_does_not_relax_non_sdk_file_rules(self):
        plan = c.prepare(self.archive, self.sdk_root, self.output)
        outside = self.file(self.base/'outside!Þ', b'test-owned strict input')
        watched = plan['input_hashes'] | {str(outside): sha(outside.read_bytes())}
        with self.assertRaises(ValueError):
            c.check_inputs(self.provider, self.sdk_root, watched, plan['tool_hashes'])

    def test_plan_checks_sdk_file_metadata_before_any_output_creation(self):
        os.link(self.sdk_root/'sdk.json', self.base/'unexpected-hardlink')
        with self.assertRaises(ValueError):
            c.prepare(self.archive, self.sdk_root, self.output)
        self.assertFalse(self.output.exists())
        self.assertEqual(self.calls, [])

    def test_bad_archive_members_refused_before_output(self):
        prefix = c.ARCHIVE_PREFIX+'/'
        cases = [('../escape', b'x', 0o644), ('/absolute', b'x', 0o644),
            (prefix+'a/../../escape', b'x', 0o644),
            (prefix+'vector', b'duplicate', 0o644),
            (prefix+'link', (tarfile.SYMTYPE, 'vector'), 0o777),
            (prefix+'hard', (tarfile.LNKTYPE, prefix+'vector'), 0o644),
            (prefix+'device', (tarfile.CHRTYPE, ''), 0o644),
            (prefix+'a', b'parent', 0o644),
            (c.ARCHIVE_PREFIX.rsplit('/', 1)[0], (tarfile.SYMTYPE, '/escape'), 0o777),
            (prefix+'mode', b'unsafe', 0o666)]
        for item in cases:
            with self.subTest(member=item[0]):
                extra = [item]
                if item[0] == prefix+'a': extra.append((prefix+'a/child', b'x', 0o644))
                self.write_archive(extra)
                with self.assertRaises(ValueError): self.prepare()
                self.assertFalse(self.output.exists())
        self.assertEqual(self.calls, [])

    def test_missing_required_header_or_notice_refused(self):
        self.write_archive(omit=('optional',))
        with self.assertRaises(ValueError): self.prepare()
        self.assertFalse(self.output.exists())
        with patch.object(c, 'REQUIRED_HEADERS', ('missing',)):
            with self.assertRaises(ValueError): c.prepare(self.archive, self.sdk_root, self.output)

    def test_pinned_archive_repeated_outer_directory_is_not_extracted(self):
        outer = c.TUPLE+'_sdk-buildroot'
        self.write_archive([(outer, (tarfile.DIRTYPE, ''), 0o755)]*2)
        result = self.prepare()
        self.assertEqual(result['selected_regular_headers'], len(c.REQUIRED_HEADERS))
        self.assertFalse((self.output/outer).exists())

    def test_wrong_archive_pin_and_existing_or_unsafe_output_refused(self):
        with patch.object(c, 'ARCHIVE_SHA256', '0'*64), self.assertRaises(ValueError): self.prepare()
        self.assertFalse(self.output.exists())
        for output in (self.root, self.root/'build/../escape'):
            with self.subTest(output=output), self.assertRaises(ValueError):
                c.prepare(self.archive, self.sdk_root, output, execute=True)
        self.output.mkdir()
        self.file(self.output/'keep', b'unchanged')
        with self.assertRaises(ValueError): self.prepare()
        self.assertEqual((self.output/'keep').read_bytes(), b'unchanged')

    def test_changed_sdk_or_source_rejects_before_prepare_and_after_command(self):
        for fault in ('sdk', 'provider'):
            target = self.sdk_root/'sdk.json' if fault == 'sdk' else c.PROVIDER
            original = target.read_bytes()
            target.write_bytes(b'drift')
            with self.subTest(fault=fault), self.assertRaises(ValueError): self.prepare()
            self.assertFalse(self.output.exists())
            target.write_bytes(original)
        original = self.fake_command
        def mutate(command, env):
            result = original(command, env)
            (self.sdk_root/'sdk.json').write_bytes(b'drift after compile')
            return result
        with patch.object(c, 'run_command', side_effect=mutate), self.assertRaises(ValueError): self.prepare()
        self.assertTrue(self.output.is_dir())
        self.assertFalse((self.output/'cxx-support.json').exists())

    def test_validator_refuses_hash_mode_extra_file_and_receipt_pin_drift(self):
        self.prepare()
        report = self.output/'cxx-support.json'; pin = sha(report.read_bytes())
        with self.assertRaises(ValueError): c.validate_support(self.output, '0'*64, self.sdk_root)
        header = self.output/'include/c++/13.3.0/vector'; original = header.read_bytes()
        header.write_bytes(b'drift')
        with self.assertRaises(ValueError): c.validate_support(self.output, pin, self.sdk_root)
        header.write_bytes(original); header.chmod(0o666)
        with self.assertRaises(ValueError): c.validate_support(self.output, pin, self.sdk_root)
        header.chmod(0o644); self.file(self.output/'extra', b'new')
        with self.assertRaises(ValueError): c.validate_support(self.output, pin, self.sdk_root)

    def test_unexpected_sdk_manifest_and_hardlinked_header_are_refused(self):
        self.prepare()
        pin = sha((self.output/'cxx-support.json').read_bytes())
        extra = self.file(self.output/'sdk.json', b'not part of this supplement')
        with self.assertRaises(ValueError): c.validate_support(self.output, pin, self.sdk_root)
        extra.unlink()
        header = self.output/'include/c++/13.3.0/vector'
        os.link(header, self.base/'external-link')
        with self.assertRaises(ValueError): c.validate_support(self.output, pin, self.sdk_root)

    def test_changed_tool_or_header_after_command_cannot_publish_receipt(self):
        original = self.fake_command
        def mutate(command, env):
            result = original(command, env)
            (self.output/'include/c++/13.3.0/vector').write_bytes(b'drift after compile')
            return result
        with patch.object(c, 'run_command', side_effect=mutate), self.assertRaises(ValueError): self.prepare()
        self.assertFalse((self.output/'cxx-support.json').exists())

    def test_failed_compile_keeps_bounded_log_without_completion_receipt(self):
        def fail(command, env):
            raise subprocess.CalledProcessError(1, command['argv'], output='fixture compile failure\n')
        with patch.object(c, 'run_command', side_effect=fail), self.assertRaises(subprocess.CalledProcessError):
            self.prepare()
        self.assertEqual((self.output/'compile-smoke.log').read_text(), 'fixture compile failure\n')
        self.assertFalse((self.output/'cxx-support.json').exists())

    def test_owned_group_timeout_stops_fixture_descendant_and_reaps_leader(self):
        killpg = os.killpg
        for leader_exits in (False, True):
            with self.subTest(leader_exits=leader_exits):
                marker = self.base/'fixture-pids'
                script = ('import os,time\nchild=os.fork()\n'
                    'if child==0:\n time.sleep(30)\nelse:\n'
                    ' open('+repr(str(marker))+',"w").write(str(os.getpid())+" "+str(child))\n'
                    ' print("fixture ready",flush=True)\n '+('os._exit(0)' if leader_exits else 'time.sleep(30)')+'\n')
                # The timeout must outlast a Python start-up on a loaded host (right after a build).
                command = {'argv': [sys.executable, '-c', script], 'cwd': str(self.base), 'timeout_seconds': 3}
                with patch.object(c.os, 'killpg', wraps=killpg) as signals:
                    with self.assertRaises(subprocess.TimeoutExpired) as failure:
                        self.real_command(command, {'PATH':'/usr/bin:/bin'})
                self.assertIn('fixture ready', failure.exception.output)
                leader, child = map(int, marker.read_text().split())
                signals.assert_called_once_with(leader, c.signal.SIGKILL)
                self.assertFalse(Path('/proc/'+str(leader)).exists())
                # SIGKILL is delivered asynchronously: the child may still show R for a moment.
                stat_path = Path('/proc/'+str(child)+'/stat')
                deadline = time.monotonic() + 5
                while True:
                    try: state = stat_path.read_text().split(') ', 1)[1].split()[0]
                    except (FileNotFoundError, ProcessLookupError):  # gone, or reaped while read
                        state = 'X'
                        break
                    if state in ('Z', 'X', 'x') or time.monotonic() > deadline: break
                    time.sleep(0.02)
                if stat_path.exists(): self.assertIn(state, ('Z', 'X', 'x'))

    def test_smoke_metadata_refuses_host_hard_float_and_wrong_elf(self):
        self.prepare()
        path = self.output/'smoke.o'
        original = path.read_bytes()
        for offset, value in ((0, b'NOPE'), (18, struct.pack('<H', 62)), (36, struct.pack('<I', 0x05000400))):
            with self.subTest(offset=offset):
                data = bytearray(original); data[offset:offset+len(value)] = value
                path.write_bytes(data)
                with self.assertRaises(ValueError): c.smoke_metadata(path, 'Machine: ARM\nVersion5 EABI\n')
        path.write_bytes(original)
        with self.assertRaises(ValueError):
            c.smoke_metadata(path, 'Machine: ARM\nVersion5 EABI\nTag_ABI_VFP_args: VFP registers\n')

    def test_wrapper_is_relocatable_and_clears_ambient_lookup(self):
        self.prepare()
        moved = self.output.with_name('oet213h-cxx-support-relocated')
        shutil.move(self.output, moved)
        relocated = c.validate_support(moved, sha((moved/'cxx-support.json').read_bytes()), self.sdk_root)
        self.assertEqual(relocated['build_output'], str(self.output))
        self.assertEqual(relocated['current_output'], str(moved))
        self.assertEqual(relocated['compiler'], str(moved/'bin'/c.COMPILER))
        tool = self.sdk_root/'toolchain/bin'/c.TUPLE
        self.file(tool.with_name(tool.name+'-g++.br_real'),
            b'#!/usr/bin/python3\nimport json,os,sys\nprint(json.dumps({"argv":sys.argv[1:],"poison":os.environ.get("CPATH"),"sdk":os.environ.get("LD_LIBRARY_PATH")}))\n', 0o755)
        env = {'PATH':'/usr/bin:/bin', 'CPATH':'/bad-host/include',
               'CPLUS_INCLUDE_PATH':'/bad-host/cxx', 'OET213H_CXX_SDK_ROOT':str(self.sdk_root)}
        result = subprocess.run([str(moved/'bin'/c.COMPILER), '-std=c++17', '-c', 'fixture.cpp'],
            env=env, capture_output=True, text=True, timeout=3, check=True)
        data = json.loads(result.stdout)
        self.assertIsNone(data['poison'])
        self.assertIn('-nostdinc++', data['argv'])
        self.assertIn(str(moved/'include/c++/13.3.0'), data['argv'])
        self.assertIn('--sysroot='+str(self.sdk_root/'toolchain'/c.TUPLE/'sysroot'), data['argv'])
        self.assertIn('-mfloat-abi=soft', data['argv'])
        self.assertNotIn('/bad-host', result.stdout)
        self.assertEqual(data['sdk'], str(self.sdk_root/'toolchain/lib'))
        missing = subprocess.run([str(moved/'bin'/c.COMPILER)], env={'PATH':'/usr/bin:/bin'},
            capture_output=True, text=True, timeout=3)
        self.assertNotEqual(missing.returncode, 0)


if __name__ == '__main__':
    unittest.main()
