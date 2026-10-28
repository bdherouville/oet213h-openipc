#!/usr/bin/env python3
"""Bounded offline platform-import/configuration tests; no actual compiler or make."""
import io
import json
import os
from pathlib import Path
import tarfile
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import import_platform as source
import configure_platform as configure


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    return source.digest(path)


class ImportTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='oet-platform-')
        self.addCleanup(self.temp.cleanup)
        root = Path(self.temp.name)
        self.os_root, self.reference, self.sources = root / 'os', root / 'reference', root / 'sources'
        self.os_root.mkdir()
        self.reference.mkdir()
        self.sources.mkdir()
        self.inputs = self.os_root / 'br-ext-oet213h/imported'
        self.lock = self.os_root / 'locks/oet213h-platform.json'
        self.cache = self.os_root / 'build/oet213h-platform-cache'
        pins = {}
        for name in (*source.RECOVERED, *source.ADAPTER_SOURCES):
            pins[name] = write(self.sources / name, ('recovered ' + name).encode())
        bundle_sha = write(self.reference / 'tools/firmware/s543-source-recovery.json',
            json.dumps({'files': pins}).encode())
        local = {name: write(self.reference / name, ('qualified ' + name).encode()) for name in source.LIVE}
        self.config = self.reference / 'build/s543-native-buildroot-repro-fixed-a/configuration.json'
        config_sha = write(self.config, json.dumps({'local_input_hashes': local}).encode())
        host_source = root / 'host-cache/acl-2.3.2.tar.xz'
        host_sha = write(host_source, b'qualified host source archive')
        build_sha = write(self.config.with_name('build.json'), json.dumps({'cached_sources': {
            'acl/acl-2.3.2.tar.xz': {'source': str(host_source), 'sha256': host_sha, 'provenance': 'offline-cache'},
            'photo/photo.tar.gz': {'source': '/not/read', 'sha256': '0' * 64, 'provenance': 'manifest-pinned-archive'},
        }}).encode())
        parser_sha = write(self.reference / source.PATCH, b'checked parser patch')
        self.archives, self.archive_pins = {}, {}
        for name, pin in source.ARCHIVES.items():
            path = root / 'archives' / pin['filename']
            sha = write(path, ('archive ' + name).encode())
            self.archives[name] = path
            self.archive_pins[name] = {**pin, 'sha256': sha}
        patches = {'ROOT': self.os_root, 'INPUTS': self.inputs, 'LOCK': self.lock, 'CACHE': self.cache,
            'BUNDLE_SHA256': bundle_sha, 'NATIVE_CONFIGURATION_SHA256': config_sha,
            'NATIVE_BUILD_SHA256': build_sha, 'PATCH_SHA256': parser_sha, 'ARCHIVES': self.archive_pins}
        for name, value in patches.items():
            manager = patch.object(source, name, value)
            manager.start()
            self.addCleanup(manager.stop)

    def test_plan_is_readonly_and_scoped_to_platform_and_adapter_sources(self):
        report = source.import_platform(self.reference, self.sources, self.archives, cache_archives=True)
        self.assertEqual(report['status'], 'platform_import_plan_no_writes')
        self.assertFalse(self.inputs.exists())
        self.assertFalse(self.lock.exists())
        self.assertFalse(self.cache.exists())
        self.assertEqual(len(report['source_categories']['media_adapter_references_not_installed']), 29)
        for name in report['files']:
            self.assertFalse(any(part in name for part in ('oet-s543-ui/', 'oet-s543-web/',
                'oet-s543-store/', 'oet-s543-runtime/', 'authorized_keys', 'host_key')))

    def test_execute_imports_exact_pins_without_replacing_existing_board(self):
        original = self.os_root / 'br-ext-oet213h/board/existing'
        write(original, b'preserve existing board')
        result = source.import_platform(self.reference, self.sources, self.archives,
            cache_archives=True, execute=True)
        self.assertEqual(original.read_bytes(), b'preserve existing board')
        self.assertEqual(result['status'], 'platform_sources_imported_not_built')
        self.assertFalse(result['photobooth_required_after_import'])
        for name, sha in result['files'].items():
            self.assertEqual(source.digest(self.os_root / name), sha)
        for name, entry in result['archives'].items():
            self.assertEqual(source.digest(self.os_root / entry['path']), self.archive_pins[name]['sha256'])
        self.assertEqual(set(result['host_archives']), {'acl/acl-2.3.2.tar.xz'})
        host = result['host_archives']['acl/acl-2.3.2.tar.xz']
        self.assertEqual(source.digest(self.os_root / host['path']), host['sha256'])
        with self.assertRaises(FileExistsError):
            source.import_platform(self.reference, self.sources, self.archives, cache_archives=True, execute=True)

    def test_source_and_archive_tampering_fail_before_output(self):
        path = self.sources / source.RECOVERED[0]
        previous = path.read_bytes()
        path.write_bytes(b'drift')
        with self.assertRaises(ValueError):
            source.import_platform(self.reference, self.sources, self.archives, cache_archives=True, execute=True)
        path.write_bytes(previous)
        self.archives['linux'].write_bytes(b'wrong kernel')
        with self.assertRaises(ValueError):
            source.import_platform(self.reference, self.sources, self.archives, cache_archives=True, execute=True)
        self.assertFalse(self.inputs.exists())
        self.assertFalse(self.cache.exists())

    def test_symlink_escape_and_unknown_archive_refused(self):
        path = self.sources / source.RECOVERED[0]
        path.unlink()
        path.symlink_to(self.config)
        with self.assertRaises(ValueError):
            source.import_platform(self.reference, self.sources, {})
        with self.assertRaises(ValueError):
            source.archive_arguments(['unknown=/tmp/example'])
        with self.assertRaises(ValueError):
            source.relative('../escape')
        base = Path(self.temp.name).resolve()
        accented = base / 'jean-françois'
        accented.mkdir()
        self.assertEqual(source.canonical(accented), accented)
        with self.assertRaises(ValueError):
            source.canonical(base / 'Bob Smith', exists=False)


class ConfigurationTests(unittest.TestCase):
    def test_kernel_delta_removes_initramfs_and_enables_block2mtd(self):
        original = ('CONFIG_ARM=y\nCONFIG_INITRAMFS_SOURCE="${BR_BINARIES_DIR}/rootfs.cpio"\nCONFIG_MODULES=y\n'
                    '# CONFIG_MTD_BLOCK2MTD is not set\n')
        result = configure.kernel_config(original)
        self.assertEqual(result, original.replace('${BR_BINARIES_DIR}/rootfs.cpio', '')
                         .replace('# CONFIG_MTD_BLOCK2MTD is not set', 'CONFIG_MTD_BLOCK2MTD=y'))
        with self.assertRaises(ValueError):
            configure.kernel_config(original.replace('# CONFIG_MTD_BLOCK2MTD is not set\n', ''))
        with self.assertRaises(ValueError):
            configure.kernel_config(result)
        with self.assertRaises(ValueError):
            configure.kernel_config(original + original)

    def test_every_oetd_build_input_is_pinned(self):
        import subprocess
        tracked = subprocess.run(['git', 'ls-files', 'oetd', 'tools/oet-probe/csrc'], cwd=configure.ROOT,
                                 capture_output=True, text=True, check=True).stdout.split()
        inputs = {f for f in tracked if not f.startswith('oetd/tests/') and f != 'oetd/.gitignore'}
        # INDEX.md feeds build.rs; the two specs are embedded by mcp.rs (include_str!).
        self.assertEqual(inputs | {'docs/spec/INDEX.md', 'docs/spec/oetd-apps.md', 'docs/spec/oetd-ui.md'},
                         set(configure.OETD_INPUTS))
        lock = json.loads(source.LOCK.read_text())
        self.assertTrue(set(configure.OWN) <= set(lock['files']))

    def test_profile_excludes_startup_and_original_applications(self):
        self.assertTrue(configure.PROFILE.name.endswith('_defconfig.in'))
        self.assertFalse(configure.PROFILE.match('*_defconfig'))
        profile = configure.PROFILE.read_text()
        self.assertIn('BR2_INIT_NONE=y', profile)
        self.assertIn('BR2_ROOTFS_POST_BUILD_SCRIPT=""', profile)
        self.assertIn('# BR2_TARGET_ROOTFS_INITRAMFS is not set', profile)
        self.assertNotIn('BR2_PACKAGE_OET_S543_UI=y', profile)
        self.assertNotIn('BR2_PACKAGE_OET_S543_RUNTIME=y', profile)
        external = (configure.EXTERNAL / 'external.mk').read_text()
        self.assertNotIn('oet-hwd.mk', external)
        self.assertEqual(external.count('include '), 4)
        self.assertIn('oetd/oetd.mk', external)
        self.assertIn('BR2_PACKAGE_OETD=y', profile)

    def test_plan_does_not_create_output_or_execute_make(self):
        with tempfile.TemporaryDirectory(prefix='oet-config-') as tmp:
            root = Path(tmp)
            output = root / 'fresh'
            lock_path = root / 'lock.json'
            lock_path.write_text('{}')
            manifest = {'files': {}, 'archives': {}}
            with patch.object(configure, 'preflight', return_value=(output, manifest, {}, None, None)), \
                    patch.object(source, 'LOCK', lock_path), patch.object(configure.subprocess, 'run') as run:
                report = configure.configure(output)
            run.assert_not_called()
            self.assertFalse(output.exists())
            self.assertFalse(report['package_builds_run'])
            self.assertFalse(report['photobooth_required'])

    def test_optional_application_selection_is_fixed_and_not_autostart(self):
        with tempfile.TemporaryDirectory(prefix='oet-config-') as tmp:
            root = Path(tmp)
            lock_path = root / 'lock.json'
            lock_path.write_text('{}')
            with patch.object(configure, 'preflight', return_value=(root / 'fresh', {}, {}, root / 'app', root / 'cargo')), \
                    patch.object(source, 'LOCK', lock_path):
                report = configure.configure(root / 'fresh', application_external=root / 'app')
            self.assertEqual(report['native_targets'], ['oet-doorbell'])
            self.assertNotIn('oet-doorbell-web', report['native_targets'])
            self.assertFalse(report['applications_auto_started'])

    def test_build_cache_refuses_unpinned_dependency_without_writes(self):
        with tempfile.TemporaryDirectory(prefix='oet-cache-') as tmp:
            root = Path(tmp)
            graph = {'host-extra': {'dl_dir': 'host-extra', 'downloads': [
                {'source': 'unknown.tar.gz', 'uris': ['https://example.invalid/unknown.tar.gz']}]}}
            result = configure.build_cache(root, graph, {'archives': {}}, ['host-extra'])
            self.assertEqual(result, [{'package': 'host-extra', 'path': 'host-extra/unknown.tar.gz'}])
            self.assertFalse((root / 'dl').exists())

    def test_build_cache_uses_exact_qualified_host_pin(self):
        with tempfile.TemporaryDirectory(prefix='oet-cache-') as tmp:
            root = Path(tmp)
            name = 'acl/acl-2.3.2.tar.xz'
            sha = write(root / 'cache/host' / name, b'pinned host source')
            lock = {'archives': {}, 'host_archives': {
                name: {'path': 'cache/host/' + name, 'sha256': sha}}}
            graph = {'host-acl': {'dl_dir': 'acl', 'downloads': [
                {'source': 'acl-2.3.2.tar.xz', 'uris': ['https://example.invalid/acl.tar.xz']}]}}
            with patch.object(configure, 'ROOT', root):
                self.assertEqual(configure.build_cache(root / 'output', graph, lock, ['host-acl']), [])
            self.assertEqual(source.digest(root / 'output/dl' / name), sha)

    def test_application_cache_ignores_unrelated_uboot_source(self):
        with tempfile.TemporaryDirectory(prefix='oet-cache-') as tmp:
            root = Path(tmp)
            graph = {
                'oet-doorbell': {'dependencies': ['toolchain'], 'downloads': []},
                'toolchain': {'dependencies': [], 'downloads': []},
                'host-uboot-tools': {'dependencies': [], 'dl_dir': 'uboot-tools', 'downloads': [
                    {'source': 'uboot-tools.tar.gz', 'uris': ['https://example.invalid/uboot-tools.tar.gz']}]}
            }
            self.assertEqual(configure.build_cache(root / 'output', graph, {'archives': {}}, ['oet-doorbell']), [])
            self.assertFalse((root / 'output/dl').exists())

    def test_safe_extract_rejects_traversal_and_validates_known_links(self):
        with tempfile.TemporaryDirectory(prefix='oet-tar-') as tmp:
            root = Path(tmp)
            archive = root / 'source.tar'
            with tarfile.open(archive, 'w') as tar:
                item = tarfile.TarInfo('prefix/../outside')
                item.size = 4
                tar.addfile(item, io.BytesIO(b'evil'))
            with self.assertRaises((ValueError, tarfile.FilterError)):
                configure.extract(archive, root / 'bad', 'prefix', 'openipc')
            self.assertFalse((root / 'outside').exists())
            with tarfile.open(archive, 'w') as tar:
                for name, target in configure.OMITTED['openipc'].items():
                    item = tarfile.TarInfo('prefix/' + name)
                    item.type = tarfile.SYMTYPE
                    item.linkname = target
                    tar.addfile(item)
                item = tarfile.TarInfo('prefix/source.c')
                item.size = 4
                tar.addfile(item, io.BytesIO(b'code'))
            result = configure.extract(archive, root / 'good', 'prefix', 'openipc')
            self.assertEqual((result / 'source.c').read_bytes(), b'code')
            self.assertFalse((result / 'general/overlay/etc/resolv.conf').exists())

    def test_git_revision_or_parent_repo_is_refused_without_export(self):
        with tempfile.TemporaryDirectory(prefix='oet-git-') as tmp:
            root = Path(tmp)
            with patch.object(configure.subprocess, 'run', return_value=SimpleNamespace(
                    returncode=0, stdout='/wrong/root\n')) as run:
                with self.assertRaises(ValueError):
                    configure.verify_git(root)
            self.assertEqual(run.call_count, 1)
            self.assertNotIn('archive', run.call_args[0][0])


if __name__ == '__main__':
    unittest.main()
