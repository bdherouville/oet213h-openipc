"""Synthetic, offline SDK contract tests; never execute imported compilers."""
from contextlib import ExitStack
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('oet213h_sdk', Path(__file__).with_name('sdk.py'))
sdk = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sdk)


def sha(data):
    return hashlib.sha256(data).hexdigest()


class SDKTests(unittest.TestCase):
    def setUp(self):
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        self.base = Path(self.stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        self.root = self.base / 'os'
        self.root.mkdir()
        self.toolchain = self.base / 'toolchain.tgz'
        self.go = self.base / 'go.tgz'
        self.pins = {}
        self.stack.enter_context(patch.object(sdk, 'ROOT', self.root))
        self.stack.enter_context(patch.object(sdk, 'ARCHIVES', self.pins))
        self.references = dict(sdk.REFERENCE_ARCHIVES)
        self.stack.enter_context(patch.object(sdk, 'REFERENCE_ARCHIVES', self.references))
        self.stack.enter_context(patch.object(sdk, 'GO_BINARY_SHA256', sha(b'fake-go')))
        self.stack.enter_context(patch.object(sdk, 'GO_VERSION_SHA256', sha(b'go1.test\n')))
        self.write_toolchain()
        self.write_archive(self.go, [
            ('go/bin/go', b'fake-go', 0o755),
            ('go/VERSION', b'go1.test\n', 0o644),
            ('go/pkg/tool/linux_amd64/compile', b'fake-compile', 0o755),
        ])
        self.pin('go', self.go)

    @staticmethod
    def write_archive(path, members):
        with tarfile.open(path, 'w:gz') as archive:
            for name, contents, mode in members:
                member = tarfile.TarInfo(name)
                member.mode = mode
                if isinstance(contents, tuple):
                    member.type = contents[0]
                    member.linkname = contents[1]
                    archive.addfile(member)
                else:
                    member.size = len(contents)
                    archive.addfile(member, io.BytesIO(contents))

    def pin(self, kind, path):
        self.pins[kind] = sdk.digest(path)
        self.references[kind] = self.pins[kind]

    def write_toolchain(self, extra=()):
        prefix = sdk.TOOLCHAIN_ROOT + '/'
        original = prefix + 'bin/' + sdk.TUPLE + '-gcc-13.3.0.br_real'
        alias = prefix + 'bin/' + sdk.TUPLE + '-gcc.br_real'
        members = [(original, b'fake-gcc', 0o755),
            (alias, (tarfile.LNKTYPE, original), 0o755)]
        for name in sdk.REQUIRED:
            if name.startswith('toolchain/'):
                relative = name[len('toolchain/'):]
                if prefix + relative != alias:
                    mode = 0o755 if relative.endswith(('/as', '/ld', '/cc1')) else 0o644
                    members.append((prefix + relative, relative.encode(), mode))
        members.extend([
            (prefix + 'lib64', (tarfile.SYMTYPE, 'lib'), 0o777),
            (prefix + 'lib/libgmp.so.10', b'host-support', 0o755),
            (prefix + 'lib/libgmp.so', (tarfile.SYMTYPE, 'libgmp.so.10'), 0o777),
            # Unsafe, unrelated links are not imported, nor are bootloader tools.
            (prefix + 'bin/fw_setenv', (tarfile.SYMTYPE, '/unrelated/fw_printenv'), 0o777),
            (prefix + 'bin/fw_printenv', b'never-import', 0o755),
            (prefix + 'bin/mkimage', b'never-import', 0o755),
            (prefix + 'share/gettext', (tarfile.SYMTYPE, '/unrelated/gettext'), 0o777),
        ])
        self.write_archive(self.toolchain, [*members, *extra])
        self.pin('toolchain', self.toolchain)

    def output(self, suffix='first'):
        return self.root / ('output-oet213h-sdk-' + suffix)

    def prepare(self, suffix='first'):
        output = self.output(suffix)
        sdk.prepare(self.toolchain, self.go, output, execute=True)
        return output

    def test_plan_has_no_output_or_input_changes(self):
        before = [sdk.digest(self.toolchain), sdk.digest(self.go)]
        result = sdk.prepare(self.toolchain, self.go, self.output())
        self.assertEqual(result['status'], 'host_only_sdk_plan')
        self.assertFalse(self.output().exists())
        self.assertEqual(before, [sdk.digest(self.toolchain), sdk.digest(self.go)])
        self.assertGreaterEqual(result['omitted_unrelated_members']['toolchain'], 4)

    def test_full_contract_is_root_independent_and_archive_paths_are_not_dependencies(self):
        first, second = self.prepare(), self.prepare('second')
        left, right = sdk.validate_sdk(first), sdk.validate_sdk(second)
        self.assertEqual(left['payload_inventory_sha256'], right['payload_inventory_sha256'])
        self.assertEqual(left['hardware'], sdk.HARDWARE)
        self.assertFalse(left['metadata']['source_closure_complete'])
        self.assertFalse(left['metadata']['board_validated'])
        self.assertEqual(Path(left['compiler']).read_bytes(), sdk.WRAPPER)
        self.assertIn(b'--sysroot="$sdk_root/', sdk.WRAPPER)
        self.assertIn(b'-mfloat-abi=soft', sdk.WRAPPER)
        self.assertNotIn(str(self.base).encode(), sdk.WRAPPER)
        self.assertNotIn(b'photobooth', sdk.WRAPPER)
        self.assertEqual((first / 'toolchain/bin' / (sdk.TUPLE + '-gcc.br_real')).read_bytes(), b'fake-gcc')
        self.assertFalse((first / 'toolchain/bin/fw_setenv').exists())
        self.assertFalse((first / 'toolchain/bin/mkimage').exists())
        link = first / 'toolchain/lib/libgmp.so'
        record = left['toolchain_files'][str(link)]
        self.assertEqual(record['symlink'], 'libgmp.so.10')
        self.assertEqual(record['mode'], stat.S_IMODE(link.resolve().stat().st_mode))
        self.assertEqual(record['resolved'], str(link.resolve()))
        self.assertIn(str(first / 'sdk.json'), left['watched_files'])
        self.toolchain.rename(self.base / 'toolchain-moved.tgz')
        self.go.rename(self.base / 'go-moved.tgz')
        self.assertEqual(sdk.validate_sdk(first)['payload_inventory_sha256'], left['payload_inventory_sha256'])

    def test_directory_modes_do_not_depend_on_umask(self):
        import os
        previous = os.umask(0o077)
        try:
            first = self.prepare()
        finally:
            os.umask(previous)
        second = self.prepare('second')
        self.assertEqual(sdk.validate_sdk(first)['payload_inventory_sha256'],
            sdk.validate_sdk(second)['payload_inventory_sha256'])
        for entry in sdk.inventory(first).values():
            if entry['type'] == 'directory':
                self.assertEqual(entry['mode'], 0o755)

    def test_existing_output_and_output_symlinks_are_refused(self):
        output = self.output()
        output.mkdir()
        with self.assertRaises(ValueError):
            sdk.prepare(self.toolchain, self.go, output, execute=True)
        other = self.output('link')
        other.symlink_to(output, target_is_directory=True)
        with self.assertRaises(ValueError):
            sdk.prepare(self.toolchain, self.go, other, execute=True)
        with self.assertRaises(ValueError):
            sdk.prepare(self.toolchain, self.go, self.base / 'outside', execute=True)

    def test_wrong_pin_refused_before_writing(self):
        self.pins['toolchain'] = '0' * 64
        with self.assertRaises(ValueError):
            sdk.prepare(self.toolchain, self.go, self.output(), execute=True)
        self.assertFalse(self.output().exists())

    def test_unsafe_archive_paths_links_and_ancestors_refused_before_writing(self):
        prefix = sdk.TOOLCHAIN_ROOT + '/'
        cases = [
            ('../outside', b'x', 0o644),
            (prefix + 'bin/' + sdk.TUPLE + '-escape', (tarfile.SYMTYPE, '../../outside'), 0o777),
            (prefix + 'bin/' + sdk.TUPLE + '-absolute', (tarfile.SYMTYPE, '/outside'), 0o777),
            (prefix + 'bin/' + sdk.TUPLE + '-hard', (tarfile.LNKTYPE, '../outside'), 0o755),
            (prefix + sdk.TUPLE + '/sysroot/usr/include', (tarfile.SYMTYPE, '../lib'), 0o777),
        ]
        for index, member in enumerate(cases):
            with self.subTest(member=member[0]):
                self.write_toolchain([member])
                output = self.output(str(index))
                with self.assertRaises(ValueError):
                    sdk.prepare(self.toolchain, self.go, output, execute=True)
                self.assertFalse(output.exists())

    def test_file_mode_added_file_and_symlink_drift_rejected(self):
        for kind in ('bytes', 'mode', 'added', 'link'):
            with self.subTest(kind=kind):
                output = self.prepare(kind)
                if kind == 'bytes':
                    (output / 'go/VERSION').write_bytes(b'changed')
                elif kind == 'mode':
                    (output / 'go/bin/go').chmod(0o644)
                elif kind == 'added':
                    (output / 'unexpected').write_bytes(b'added')
                else:
                    link = output / 'toolchain/lib/libgmp.so'
                    link.unlink()
                    link.symlink_to(self.go)
                with self.assertRaises(ValueError):
                    sdk.validate_sdk(output)

    def test_manifest_drift_and_independent_go_pin_rejected(self):
        output = self.prepare()
        path = output / 'sdk.json'
        manifest = json.loads(path.read_text())
        manifest['metadata']['revisions']['linux'] = '0' * 40
        path.write_text(json.dumps(manifest))
        with self.assertRaises(ValueError):
            sdk.validate_sdk(output)
        output = self.prepare('go-pin')
        (output / 'go/bin/go').write_bytes(b'modified-go')
        path = output / 'sdk.json'
        manifest = json.loads(path.read_text())
        manifest['inventory'] = sdk.inventory(output)
        manifest['payload_inventory_sha256'] = sdk.checksum(manifest['inventory'])
        path.write_text(json.dumps(manifest))
        with self.assertRaisesRegex(ValueError, 'pinned Go'):
            sdk.validate_sdk(output)


if __name__ == '__main__':
    unittest.main()
