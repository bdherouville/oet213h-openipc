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

    def test_init_starts_network_and_media_but_no_storage_write_or_application(self):
        text = ram.INIT.read_text()
        import subprocess
        subprocess.run(['sh', '-n', str(ram.INIT)], check=True)
        for token in ('dropbear ', 'reboot', 'oet-ui ', 'oet-emmc ',
                'oet-usb ', 'devmem ', '/sys/class/gpio', 'mkfs', 'of=', 'mount /dev/mmc'):
            self.assertNotIn(token, text)
        # The eMMC is only ever read, for the U-Boot env.
        self.assertEqual(text.count('/dev/mmc'), 1)
        self.assertIn('dd if=/dev/mmcblk0 bs=64k skip=8 count=1', text)
        self.assertIn('udhcpc -i eth0', text)
        for step in ('/usr/sbin/oet-camera-start', '/usr/sbin/oet-video-start', 'insmod /lib/modules/oet_fb.ko', 'OET_MEDIA'):
            self.assertIn(step, text)
        self.assertIn('OET_OS_RAM_ADMISSION_ONLY', text)


if __name__ == '__main__':
    unittest.main()
