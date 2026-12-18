import stat
import struct
import unittest
import zlib
from pathlib import Path
from unittest.mock import patch

import build_ram_admission as ram


def entry(name, data=b'', mode=stat.S_IFREG | 0o644, links=1):
    encoded = name.encode() + b'\0'
    header = b'070701' + b''.join(f'{v:08x}'.encode() for v in
        (1, mode, 0, 0, links, 0, len(data), 0, 0, 0, 0, len(encoded), 0))
    result = header + encoded
    result += bytes(-len(result) % 4)
    return result + data + bytes(-len(data) % 4)


class Admission(unittest.TestCase):
    def fixture(self):
        return (entry('init', b'old init', stat.S_IFREG | 0o755) +
            entry('etc/oet-release', b'old release') + entry('lib/module', b'unchanged') +
            entry('TRAILER!!!'))

    def test_only_two_payloads_change_and_release_is_deterministic(self):
        data = self.fixture()
        changed, release, count = ram.rewrite(data, b'new init')
        self.assertEqual(count, 3)
        self.assertEqual(ram.rewrite(data, b'new init'), (changed, release, count))
        before, tail = ram.records(data)
        after, tail2 = ram.records(changed)
        self.assertEqual(tail, tail2)
        self.assertEqual(before[2], after[2])
        self.assertEqual(after[0][1][after[0][2]:after[0][2] + after[0][3]], b'new init')
        self.assertNotEqual(release, ram.rewrite(data, b'other init')[1])

    def test_added_member_is_appended_executable_and_changes_release(self):
        data = self.fixture()
        plain = ram.rewrite(data, b'new init')
        changed, release, count = ram.rewrite(data, b'new init', {'usr/sbin/oetd': (b'\x7fELF', 0o755)})
        rows, _ = ram.records(changed)
        self.assertEqual([r[0] for r in rows], ['init', 'etc/oet-release', 'lib/module', 'usr/sbin/oetd'])
        name, raw, pos, size, mode, links = rows[3]
        self.assertEqual((raw[pos:pos + size], mode, links), (b'\x7fELF', stat.S_IFREG | 0o755, 1))
        before = ram.records(plain[0])[0]
        self.assertEqual((rows[0], rows[2]), (before[0], before[2]))
        self.assertNotEqual(release, plain[1])
        d = ram.records(ram.rewrite(data, b'new init', {'rom': (None, 0o755)})[0])[0][3]
        self.assertEqual((d[0], d[3], d[4]), ('rom', 0, stat.S_IFDIR | 0o755))
        with self.assertRaises(ValueError):  # already present: duplicate member
            ram.rewrite(data, b'new init', {'lib/module': (b'x', 0o755)})

    def test_removed_member_is_dropped_and_changes_release(self):
        data = self.fixture()
        plain = ram.rewrite(data, b'new init')
        changed, release, _ = ram.rewrite(data, b'new init', removed=('lib/module',))
        self.assertEqual([r[0] for r in ram.records(changed)[0]], ['init', 'etc/oet-release'])
        self.assertNotEqual(release, plain[1])
        with self.assertRaises(ValueError):  # absent member
            ram.rewrite(data, b'new init', removed=('usr/bin/oet-web',))
        for name in ram.REMOVED:  # the L3 binaries the reference cpio carries: nothing the platform starts names them
            self.assertNotIn(name.rsplit('/', 1)[1], ram.OET_START.read_text() + ram.INIT.read_text())

    def test_malformed_traversal_duplicate_and_hardlink_delta_refused(self):
        for data in (b'bad', self.fixture()[:-3], entry('../init') + entry('TRAILER!!!'),
                entry('init') + entry('init') + entry('TRAILER!!!'),
                entry('init', mode=stat.S_IFREG | 0o755, links=2) +
                entry('etc/oet-release') + entry('TRAILER!!!')):
            with self.subTest(data=data[:40]), self.assertRaises(ValueError):
                ram.rewrite(data, b'new init')

    def test_image_header_and_payload_crcs_are_correct(self):
        data = ram.uimage(b'kernel', 'admission')
        h = struct.unpack('>7I4B32s', data[:64])
        self.assertEqual(h[0], 0x27051956)
        self.assertEqual(h[1], zlib.crc32(data[:4] + bytes(4) + data[8:64]))
        self.assertEqual(h[3:7], (6, 0x80008000, 0x80008000, zlib.crc32(b'kernel')))
        with self.assertRaises(ValueError):
            ram.uimage(b'kernel', 'x' * 33)
        with self.assertRaises(ValueError):
            ram.uimage(bytes((16 << 20) - 63), 'admission')

    def test_ram_init_runs_the_shared_start_then_a_console(self):
        text = ram.INIT.read_text()
        positions = [text.index(s) for s in ('echo OET_OS_RAM_ADMISSION_ONLY', '\n/usr/sbin/oet-start\n', 'cttyhack /bin/sh')]
        self.assertEqual(positions, sorted(positions))
        self.assertIn('::sysinit:/usr/sbin/oet-start', ram.INITTAB.read_text())
        self.assertNotIn('setsid', ''.join(l for l in ram.INITTAB.read_text().splitlines(True) if not l.startswith('#')))

    def test_init_starts_network_and_media_but_no_storage_write_or_application(self):
        text = ram.OET_START.read_text()
        import subprocess
        subprocess.run(['sh', '-n', str(ram.OET_START)], check=True)
        for token in ('dropbear ', 'reboot', 'oet-ui ', 'oet-emmc ',
                'oet-usb ', 'devmem ', '/sys/class/gpio', 'mkfs', 'of=', 'mount /dev/mmc'):
            self.assertNotIn(token, text)
        # The eMMC is only ever read, for the U-Boot env.
        self.assertEqual(text.count('/dev/mmc'), 1)
        self.assertIn('dd if=/dev/mmcblk0 bs=64k skip=8 count=1', text)
        self.assertIn('udhcpc -i eth0', text)
        self.assertIn('ntpd -p ', text)
        self.assertIn('hwclock -u -w', text)
        self.assertIn("TZ='CET-1CEST,M3.5.0/2,M10.5.0/3'", text)
        steps = ('/usr/sbin/oet-camera-start', '/usr/sbin/oet-video-start', 'insmod /lib/modules/oet_fb.ko',
            'echo "OET_MEDIA', 'insmod /lib/modules/fat.ko', 'insmod /lib/modules/vfat.ko', 'dmesg -n 1',
            'while /usr/sbin/oetd </dev/null >/dev/console 2>&1; [ $? -eq 134 ]; do sleep 2; done ) &', 'ln -sf /usr/sbin/oetd /bin/nc')
        positions = [text.index(step) for step in steps]
        self.assertEqual(positions, sorted(positions))
        self.assertIn('on tmpfs /run', text)
        self.assertLess(text.index('on proc /proc'), text.index('on sysfs /sys'))

    def test_changed_members_take_the_release(self):
        data = (entry('init', b'old', stat.S_IFREG | 0o755) + entry('etc/oet-release', b'r') +
            entry('etc/hostname', b'old-host') + entry('TRAILER!!!'))
        out, release, _ = ram.rewrite(data, b'new', changed={'etc/hostname': b'h @RELEASE@'})
        rows = {r[0]: r[1][r[2]:r[2] + r[3]] for r in ram.records(out)[0]}
        self.assertEqual(rows['etc/hostname'], b'h ' + release.encode())
        self.assertNotEqual(release, ram.rewrite(data, b'new', changed={'etc/hostname': b'other'})[1])
        with self.assertRaises(ValueError):  # only existing members change
            ram.rewrite(data, b'new', changed={'etc/absent': b'x'})

    def test_the_ram_image_has_its_own_version(self):
        self.assertIn(b'GITHUB_VERSION="@RELEASE@-ram"', ram.OS_RELEASE_RAM)
        self.assertIn(b'GITHUB_VERSION="@RELEASE@"', ram.OS_RELEASE)
        self.assertEqual(ram.OS_RELEASE_RAM.count(b'-ram'), 1)

    def test_flash_kernel_names_the_soc_and_dates_by_payload(self):
        a, b = ram.flash_kernel(b'kernel one', '4.9.37'), ram.flash_kernel(b'kernel two', '4.9.37')
        self.assertEqual(a[32:64].rstrip(b'\0').decode().split('-')[2], 'hi3516cv500')
        self.assertNotEqual(a[8:12], b[8:12])
        self.assertEqual(a[8:12], ram.flash_kernel(b'kernel one', '4.9.37')[8:12])

    def test_os_tar_holds_the_two_images_and_is_deterministic(self):
        import tarfile, tempfile
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / 'uImage.hi3516cv500').write_bytes(b'kernel')
            (d / 'rootfs.squashfs.hi3516cv500').write_bytes(b'rootfs')
            paths = [d / 'uImage.hi3516cv500', d / 'rootfs.squashfs.hi3516cv500']
            ram.os_tar(d / 'a.tar', paths)
            ram.os_tar(d / 'b.tar', paths)
            self.assertEqual((d / 'a.tar').read_bytes(), (d / 'b.tar').read_bytes())
            with tarfile.open(d / 'a.tar') as t:
                self.assertEqual(t.getnames(), ['uImage.hi3516cv500', 'rootfs.squashfs.hi3516cv500'])
                self.assertEqual(t.extractfile('rootfs.squashfs.hi3516cv500').read(), b'rootfs')

    def test_squashfs_keeps_owners_devices_links_and_takes_the_init(self):
        import shutil, subprocess, tempfile
        tool = shutil.which('mksquashfs') or '/sbin/mksquashfs'
        if not Path(tool).exists():
            self.skipTest('no mksquashfs')
        def dev(name, mode, major, minor):
            e = bytearray(entry(name, mode=mode))
            e[78:94] = f'{major:08x}{minor:08x}'.encode()
            return bytes(e)
        owned = bytearray(entry('var/www', mode=stat.S_IFDIR | 0o755))
        owned[22:38] = f'{33:08x}{33:08x}'.encode()
        link = lambda name, data: bytearray(entry(name, data, stat.S_IFREG | 0o755, links=2))
        l1, l2 = link('lib/a.so', b''), link('opt/a.so', b'LIB')
        l1[6:14] = l2[6:14] = b'00000042'
        data = (entry('init', b'ram init', stat.S_IFREG | 0o755) + entry('dev', mode=stat.S_IFDIR | 0o755) +
            dev('dev/console', stat.S_IFCHR | 0o620, 5, 1) + entry('var', mode=stat.S_IFDIR | 0o755) + bytes(owned) +
            entry('lib', mode=stat.S_IFDIR | 0o755) + entry('opt', mode=stat.S_IFDIR | 0o755) + bytes(l1) + bytes(l2) +
            entry('bin', mode=stat.S_IFDIR | 0o755) + entry('bin/sh', b'busybox', stat.S_IFLNK | 0o777) + entry('TRAILER!!!'))
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / 'tmp').mkdir()
            ram.squashfs(data, {'init': b'#!/bin/sh\nflash init\n'}, t / 'fs', t / 'tmp', tool)
            ls = subprocess.run([tool.replace('mksquashfs', 'unsquashfs'), '-lln', str(t / 'fs')],
                capture_output=True, text=True, check=True).stdout
            subprocess.run([tool.replace('mksquashfs', 'unsquashfs'), '-q', '-d', str(t / 'x'), str(t / 'fs'), 'init', 'lib/a.so'],
                capture_output=True, check=True)
            self.assertEqual((t / 'x/init').read_bytes(), b'#!/bin/sh\nflash init\n')
            self.assertEqual((t / 'x/lib/a.so').read_bytes(), b'LIB')
        row = lambda n: next(l for l in ls.splitlines() if l.endswith('/' + n) or ('/' + n + ' -> ') in l)
        self.assertRegex(row('dev/console'), r'^crw--w---- 0/0 +5, +1 ')
        self.assertRegex(row('var/www'), r'^drwxr-xr-x 33/33 ')
        self.assertRegex(row('init'), r'^-rwxr-xr-x 0/0 ')
        self.assertIn('-> busybox', row('bin/sh'))

    def test_preinstall_app_injects_into_squashfs_only(self):
        import tempfile
        with tempfile.TemporaryDirectory() as t:
            t = Path(t).resolve()
            tar_a = t / 'demo.tar'
            tar_a.write_bytes(b'tar-payload-a')
            bad_ext = t / 'demo.txt'
            bad_ext.write_bytes(b'nope')
            dup_dir = t / 'sub'
            dup_dir.mkdir()
            tar_dup = dup_dir / 'demo.tar'
            tar_dup.write_bytes(b'tar-payload-dup')

            # Validation: must be absolute existing .tar with unique basenames.
            with self.assertRaises(ValueError):
                ram.preinstall_entries([Path('relative.tar')])
            with self.assertRaises(FileNotFoundError):
                ram.preinstall_entries([t / 'missing.tar'])
            with self.assertRaises(ValueError):
                ram.preinstall_entries([bad_ext])
            with self.assertRaises(ValueError):
                ram.preinstall_entries([tar_a, tar_dup])

            extra = ram.preinstall_entries([tar_a])
            self.assertEqual(extra, {'usr/share/oetd/preinstall/demo.tar': (b'tar-payload-a', 0o644)})

            # RAM CPIO does not receive preinstall apps.
            data = (entry('init', b'ram init', stat.S_IFREG | 0o755) +
                entry('etc', mode=stat.S_IFDIR | 0o755) +
                entry('etc/oet-release', b'old') +
                entry('usr', mode=stat.S_IFDIR | 0o755) +
                entry('usr/share', mode=stat.S_IFDIR | 0o755) +
                entry('TRAILER!!!'))
            ram_cpio, _, _ = ram.rewrite(data, b'new init')
            ram_names = [r[0] for r in ram.records(ram_cpio)[0]]
            self.assertFalse(any('preinstall' in n for n in ram_names))

            # SquashFS staging + pseudo file receive the preinstall tar as 0644 root:root.
            tmp = t / 'tmp'
            tmp.mkdir()
            captured = {}

            def fake_mksquashfs(cmd, **kwargs):
                staged = Path(cmd[1]) / 'usr/share/oetd/preinstall/demo.tar'
                captured['bytes'] = staged.read_bytes()
                captured['mode'] = stat.S_IMODE(staged.stat().st_mode)
                captured['pseudo'] = (tmp / 'pseudo').read_text().splitlines()

            with patch.object(ram.subprocess, 'run', side_effect=fake_mksquashfs):
                ram.squashfs(ram_cpio, {'init': b'flash init'}, t / 'out.sqfs', tmp, extra=extra)

            self.assertEqual(captured['bytes'], b'tar-payload-a')
            self.assertEqual(captured['mode'], 0o644)
            self.assertIn('usr/share/oetd m 755 0 0', captured['pseudo'])
            self.assertIn('usr/share/oetd/preinstall m 755 0 0', captured['pseudo'])
            self.assertIn('usr/share/oetd/preinstall/demo.tar m 644 0 0', captured['pseudo'])
            # Existing CPIO dirs are not duplicated in pseudo.
            self.assertEqual(captured['pseudo'].count('usr/share m 755 0 0'), 1)


if __name__ == '__main__':
    unittest.main()
