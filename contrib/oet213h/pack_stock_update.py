#!/usr/bin/env python3
"""Package an OpenIPC OS (+ optional L3 app) into a stock Uniview OET-213H HTTP update ZIP.

Produces a 5-member uncompressed ZIP_STORED archive compatible with stock OET-213H
`sdk_update` / `update_move` / `mmcwrite`:
  1. uimage.bin     - RSA-1024 + AES-128-CBC (2 MiB framed) kernel uImage (<= 16 MiB)
  2. program.bin    - RSA-1024 + AES-128-CBC (2 MiB framed) Android sparse v1 (304 MiB)
  3. VERSION        - Stock metadata with updated MD5s, NO_NEED_WRITE_CONFIG_BAK=TRUE, no U-Boot/logo
  4. matchtable.csv - Stock matchtable for profile (l08 or c10)
  5. verinfo.ver    - Single-line SOFT_OUT_VER

No proprietary keys or vendor binaries are embedded in this script.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import zipfile
import zlib

try:
    from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
    _HAS_CRYPTOGRAPHY = True
except ImportError:
    _HAS_CRYPTOGRAPHY = False

BODY_BLOCK = 2 * 1024 * 1024  # 2 MiB native framing block
KERNEL_MAX_BYTES = 16 * 1024 * 1024  # 16 MiB (/dev/mtd_kernel == OpenIPC mtd0)
PROGRAM_PARTITION_BYTES = 304 * 1024 * 1024  # 318,767,104 B (/dev/mtd_program == OpenIPC mtd1)
SPARSE_BLOCK_SIZE = 4096
SPARSE_TOTAL_BLOCKS = PROGRAM_PARTITION_BYTES // SPARSE_BLOCK_SIZE  # 77,824

UIMAGE_MAGIC = b'\x27\x05\x19\x56'
SQUASHFS_MAGIC = b'hsqs'
SPARSE_MAGIC = 0xED26FF3A
CHUNK_RAW = 0xCAC1
CHUNK_DONT_CARE = 0xCAC3

SPARSE_HEADER = struct.Struct('<IHHHHIIII')
SPARSE_CHUNK = struct.Struct('<HHII')

MEMBERS = ('uimage.bin', 'program.bin', 'VERSION', 'matchtable.csv', 'verinfo.ver')
METADATA_MEMBERS = ('VERSION', 'matchtable.csv', 'verinfo.ver')
FORBIDDEN_RE = re.compile(rb'u-?boot|bootlogo|VERSION_uboot', re.I)

REF_OUTVER = b'QPTS-B2209.3.19.CWE001.200825'
REF_OUTVER_US = b'QPTS_B2209.3.19.CWE001.200825'
REF_INVER = b'QPTSV200R002B09D003SP19CWE001'

PROFILES: dict[str, tuple[bytes, bytes]] = {
    'c10': (b'QPTS-B2209.3.15.C10.200518', b'QPTSV200R002B09D003SP15C10'),
    'l08': (b'QPTS-B2209.3.15.L08.200513', b'QPTSV200R002B09D003SP15L08'),
}

SQUASHFS_COMP_MAP = {
    1: 'gzip',
    2: 'lzma',
    3: 'lzo',
    4: 'xz',
    5: 'lz4',
    6: 'zstd',
}


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


# ---------------------------------------------------------------------------
# RSA-1024 + AES-128-CBC 2 MiB framing envelope
# ---------------------------------------------------------------------------

def validate_rsa_key(n: int, e: int, d: int) -> tuple[int, int, int]:
    require(n.bit_length() == 1024, f'Expected 1024-bit RSA modulus, got {n.bit_length()} bits')
    require(e > 1 and d > 1, 'Invalid RSA exponent')
    require(pow(pow(42, e, n), d, n) == 42, 'RSA key validation failed')
    return (n, e, d)


def extract_rsa_key_from_updater(updater_path: Path) -> tuple[int, int, int]:
    """Extract stock RSA-1024 (n, e, d) from an archived `update_move` binary."""
    data = updater_path.read_bytes()
    require(len(data) >= 0xC3D0, 'Updater binary too small to contain key pool')
    values: list[int] = []
    for pool in range(0xC3C4, 0xC3D0, 4):
        offset = struct.unpack_from('<I', data, pool)[0] - 0x10000
        require(0 <= offset < len(data), f'Key pointer offset out of range: {offset:#x}')
        end = data.index(b'\0', offset)
        encoded = data[offset:end]
        require(len(encoded) > 0 and len(encoded) % 2 == 0, 'Malformed encoded key string')
        raw = bytes(
            ((((encoded[i] - 33) // 5) << 4) | ((encoded[i + 1] - 33) // 5))
            ^ (0x5A if i % 4 == 0 else 0xA5)
            for i in range(0, len(encoded), 2)
        )
        values.append(int(raw, 16))
    return validate_rsa_key(values[0], values[1], values[2])


def _parse_int(val: int | str) -> int:
    if isinstance(val, int):
        return val
    if isinstance(val, str):
        s = val.strip()
        if s.lower().startswith('0x'):
            return int(s, 16)
        if any(c in 'abcdefABCDEF' for c in s):
            return int(s, 16)
        return int(s, 10)
    raise ValueError(f'Unsupported RSA key field type: {type(val).__name__}')


def load_rsa_key_json(path: Path) -> tuple[int, int, int]:
    """Load RSA-1024 (n, e, d) from a local JSON file with keys {"n", "e", "d"}."""
    obj = json.loads(path.read_text(encoding='utf-8'))
    require(isinstance(obj, dict) and all(k in obj for k in ('n', 'e', 'd')),
            'RSA key JSON must contain keys "n", "e", "d"')
    return validate_rsa_key(_parse_int(obj['n']), _parse_int(obj['e']), _parse_int(obj['d']))


def _rsa_pkcs1_v15_encrypt(message: bytes, n: int, e: int) -> bytes:
    k = (n.bit_length() + 7) // 8
    require(k == 128, 'Expected 128-byte RSA-1024 block')
    ps_len = k - len(message) - 3
    require(ps_len >= 8, 'Message too long for RSA PKCS#1 v1.5 block')
    ps = bytearray()
    while len(ps) < ps_len:
        ps.extend(b for b in os.urandom(ps_len - len(ps) + 16) if b != 0)
    em = b'\x00\x02' + bytes(ps[:ps_len]) + b'\x00' + message
    return pow(int.from_bytes(em, 'big'), e, n).to_bytes(k, 'big')


def _aes_128_cbc_crypt(key: bytes, iv: bytes, data: bytes, *, encrypt: bool) -> bytes:
    require(len(key) == 16 and len(iv) == 16, 'AES-128 requires 16-byte key and IV')
    require(len(data) % 16 == 0, 'AES-CBC nopad input must be 16-byte aligned')
    if _HAS_CRYPTOGRAPHY:
        cipher = Cipher(algorithms.AES(key), modes.CBC(iv))
        ctx = cipher.encryptor() if encrypt else cipher.decryptor()
        return ctx.update(data) + ctx.finalize()
    flag = '-e' if encrypt else '-d'
    proc = subprocess.run(
        ['openssl', 'enc', '-aes-128-cbc', flag, '-nopad', '-K', key.hex(), '-iv', iv.hex()],
        input=data,
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f'openssl aes-128-cbc failed: {proc.stderr.decode(errors="replace")}')
    return proc.stdout


def envelope(plaintext: bytes, key: tuple[int, int, int]) -> bytes:
    """Wrap plaintext in the stock 128-byte RSA + 2 MiB-aligned AES-128-CBC envelope."""
    require(0 < len(plaintext) < (1 << 32), 'Invalid plaintext length')
    n, e, _ = key
    aes_key = os.urandom(16)
    header = _rsa_pkcs1_v15_encrypt(aes_key + struct.pack('<I', len(plaintext)), n, e)
    pad_len = (-len(plaintext)) % BODY_BLOCK
    padded = plaintext + (b'\x00' * pad_len)
    ciphertext = _aes_128_cbc_crypt(aes_key, aes_key, padded, encrypt=True)
    return header + ciphertext


def decode_envelope(payload: bytes, key: tuple[int, int, int]) -> bytes:
    """Decode and validate a stock RSA + 2 MiB-aligned AES-128-CBC envelope."""
    n, _, d = key
    require(
        len(payload) >= 128 + BODY_BLOCK and (len(payload) - 128) % BODY_BLOCK == 0,
        'Native envelope requires non-empty 2 MiB body blocks',
    )
    header = pow(int.from_bytes(payload[:128], 'big'), d, n).to_bytes(128, 'big')
    require(header[:2] == b'\x00\x02', 'Invalid RSA PKCS#1 v1.5 header prefix')
    try:
        sep = header.index(0, 2)
    except ValueError as exc:
        raise ValueError('Missing RSA PKCS#1 v1.5 padding separator') from exc
    require(sep >= 10 and len(header[sep + 1:]) == 20, 'Invalid RSA header padding or payload length')
    aes_key = header[sep + 1:sep + 17]
    length = struct.unpack('<I', header[-4:])[0]
    body_len = len(payload) - 128
    require(0 < length <= body_len and (body_len - length) < BODY_BLOCK, 'Invalid plaintext extent in RSA header')
    plaintext = _aes_128_cbc_crypt(aes_key, aes_key, payload[128:], encrypt=False)
    return plaintext[:length]


# ---------------------------------------------------------------------------
# uImage validation
# ---------------------------------------------------------------------------

def validate_uimage(image: bytes) -> dict:
    """Validate legacy U-Boot uImage header magic, size limit (<= 16 MiB), and CRCs."""
    require(64 < len(image) <= KERNEL_MAX_BYTES,
            f'uImage size {len(image)} out of range (65..{KERNEL_MAX_BYTES})')
    require(image[:4] == UIMAGE_MAGIC, 'Invalid uImage magic (expected 0x27051956)')
    header = bytearray(image[:64])
    expected_hcrc = int.from_bytes(header[4:8], 'big')
    header[4:8] = b'\x00\x00\x00\x00'
    actual_hcrc = zlib.crc32(header) & 0xFFFFFFFF
    require(actual_hcrc == expected_hcrc,
            f'uImage header CRC mismatch ({actual_hcrc:#010x} != {expected_hcrc:#010x})')
    data_size = int.from_bytes(image[12:16], 'big')
    require(len(image) - 64 == data_size,
            f'uImage payload size mismatch ({len(image) - 64} != {data_size})')
    expected_dcrc = int.from_bytes(image[24:28], 'big')
    actual_dcrc = zlib.crc32(image[64:]) & 0xFFFFFFFF
    require(actual_dcrc == expected_dcrc,
            f'uImage payload CRC mismatch ({actual_dcrc:#010x} != {expected_dcrc:#010x})')
    return {'size': len(image), 'data_size': data_size, 'hcrc': f'{actual_hcrc:08x}', 'dcrc': f'{actual_dcrc:08x}'}


# ---------------------------------------------------------------------------
# Android sparse v1 image builder & validator
# ---------------------------------------------------------------------------

def build_preserve_sparse(
    partition_bytes: int = PROGRAM_PARTITION_BYTES,
    block_size: int = SPARSE_BLOCK_SIZE,
) -> bytes:
    """Build a 40-byte all-DONT_CARE Android sparse v1 image covering partition_bytes."""
    require(block_size > 0 and block_size % 512 == 0, 'block_size must be a positive multiple of 512')
    require(partition_bytes > 0 and partition_bytes % block_size == 0, 'partition_bytes must align to block_size')
    total_blocks = partition_bytes // block_size
    header = SPARSE_HEADER.pack(SPARSE_MAGIC, 1, 0, 28, 12, block_size, total_blocks, 1, 0)
    chunk = SPARSE_CHUNK.pack(CHUNK_DONT_CARE, 0, total_blocks, 12)
    return header + chunk


def build_full_sparse(
    rootfs: bytes,
    partition_bytes: int = PROGRAM_PARTITION_BYTES,
    block_size: int = SPARSE_BLOCK_SIZE,
) -> bytes:
    """Build an Android sparse v1 image with RAW SquashFS + trailing DONT_CARE up to partition_bytes."""
    require(block_size > 0 and block_size % 512 == 0, 'block_size must be a positive multiple of 512')
    require(partition_bytes > 0 and partition_bytes % block_size == 0, 'partition_bytes must align to block_size')
    require(len(rootfs) >= 96 and rootfs[:4] == SQUASHFS_MAGIC, 'rootfs must be a valid SquashFS image (magic hsqs)')
    pad_len = (-len(rootfs)) % block_size
    padded = rootfs + (b'\x00' * pad_len)
    raw_blocks = len(padded) // block_size
    total_blocks = partition_bytes // block_size
    require(0 < raw_blocks <= total_blocks,
            f'rootfs padded size {len(padded)} exceeds partition size {partition_bytes}')
    dont_care_blocks = total_blocks - raw_blocks
    chunk_count = 2 if dont_care_blocks > 0 else 1
    header = SPARSE_HEADER.pack(SPARSE_MAGIC, 1, 0, 28, 12, block_size, total_blocks, chunk_count, 0)
    chunks = [SPARSE_CHUNK.pack(CHUNK_RAW, 0, raw_blocks, 12 + len(padded)), padded]
    if dont_care_blocks > 0:
        chunks.append(SPARSE_CHUNK.pack(CHUNK_DONT_CARE, 0, dont_care_blocks, 12))
    return header + b''.join(chunks)


def inspect_sparse(data: bytes, partition_bytes: int = PROGRAM_PARTITION_BYTES) -> dict:
    """Validate Android sparse v1 structure consumed by stock mmcwrite."""
    size = len(data)
    require(28 <= size <= 512 * 1024 * 1024, 'Invalid sparse image size')
    magic, major, minor, hs, cs, block, blocks, chunks, checksum = SPARSE_HEADER.unpack_from(data, 0)
    require((magic, major, minor, hs, cs) == (SPARSE_MAGIC, 1, 0, 28, 12), 'Unsupported Android sparse v1 header')
    require(block > 0 and block % 512 == 0, 'Sparse block size must align to 512 bytes')
    require(block * blocks == partition_bytes,
            f'Sparse expanded size {block * blocks} != partition size {partition_bytes}')
    require(0 < chunks <= (size - 28) // 12, 'Invalid sparse chunk count')
    require(checksum == 0, 'Non-zero sparse header checksum unsupported')

    pos = 28
    total = 0
    raw = 0
    skipped = 0
    raw_slices: list[tuple[int, int]] = []
    for idx in range(chunks):
        require(pos + 12 <= size, f'Truncated sparse chunk header {idx}')
        kind, reserved, count, length = SPARSE_CHUNK.unpack_from(data, pos)
        pos += 12
        require(reserved == 0 and count > 0, f'Invalid sparse chunk {idx}')
        require(kind in (CHUNK_RAW, CHUNK_DONT_CARE), f'Unsupported sparse chunk type {kind:#x}')
        payload_len = block * count if kind == CHUNK_RAW else 0
        require(length == 12 + payload_len, f'Invalid sparse chunk length in chunk {idx}')
        require(pos + payload_len <= size, f'Truncated sparse chunk payload {idx}')
        if kind == CHUNK_RAW:
            raw_slices.append((pos, pos + payload_len))
            raw += count
        else:
            skipped += count
        pos += payload_len
        total += count
        require(total <= blocks, 'Sparse chunks exceed partition block count')

    require(total == blocks and pos == size, 'Sparse block sum mismatch or trailing data')
    return {
        'partition_bytes': partition_bytes,
        'block_size': block,
        'chunks': chunks,
        'raw_bytes': raw * block,
        'preserved_bytes': skipped * block,
        'raw_slices': raw_slices,
    }


# ---------------------------------------------------------------------------
# OS tarball extraction & SquashFS app-tar preinstall injection
# ---------------------------------------------------------------------------

def extract_from_os_tar(os_tar_path: Path, *, need_rootfs: bool) -> tuple[bytes, bytes | None]:
    """Extract uImage and (optionally) rootfs.squashfs from an oet213h-os.tar archive."""
    kernel_members: list[tarfile.TarInfo] = []
    rootfs_members: list[tarfile.TarInfo] = []
    with tarfile.open(os_tar_path, 'r:*') as tf:
        for member in tf.getmembers():
            if not member.isfile():
                continue
            base = PurePosixPath(member.name).name
            if base == 'uImage' or base.startswith('uImage.'):
                kernel_members.append(member)
            elif base == 'rootfs.squashfs' or base.startswith('rootfs.squashfs.'):
                rootfs_members.append(member)
        require(len(kernel_members) == 1,
                f'Expected exactly 1 uImage member in {os_tar_path}, found {len(kernel_members)}')
        kernel_fh = tf.extractfile(kernel_members[0])
        require(kernel_fh is not None, 'Failed to read uImage from OS tarball')
        kernel_bytes = kernel_fh.read()

        rootfs_bytes: bytes | None = None
        if need_rootfs:
            require(len(rootfs_members) == 1,
                    f'Expected exactly 1 rootfs.squashfs member in {os_tar_path}, found {len(rootfs_members)}')
            rootfs_fh = tf.extractfile(rootfs_members[0])
            require(rootfs_fh is not None, 'Failed to read rootfs.squashfs from OS tarball')
            rootfs_bytes = rootfs_fh.read()
    return kernel_bytes, rootfs_bytes


def inject_app_tar_into_squashfs(rootfs_bytes: bytes, app_tar_path: Path) -> bytes:
    """Unpack rootfs.squashfs, inject usr/share/oetd/preinstall/<basename> (0644), and repack."""
    require(len(rootfs_bytes) >= 96 and rootfs_bytes[:4] == SQUASHFS_MAGIC,
            'Input rootfs is not a valid SquashFS image')
    require(app_tar_path.is_file(), f'App tarball not found: {app_tar_path}')
    block_size = struct.unpack_from('<I', rootfs_bytes, 12)[0]
    comp_id = struct.unpack_from('<H', rootfs_bytes, 20)[0]
    comp = SQUASHFS_COMP_MAP.get(comp_id, 'xz')
    if block_size < 4096 or (block_size & (block_size - 1)) != 0:
        block_size = 131072

    with tempfile.TemporaryDirectory(prefix='oet-sqfs-') as tmp:
        tmp_dir = Path(tmp)
        in_sqfs = tmp_dir / 'in.squashfs'
        out_sqfs = tmp_dir / 'out.squashfs'
        root_dir = tmp_dir / 'root'
        in_sqfs.write_bytes(rootfs_bytes)

        unsq = subprocess.run(
            ['unsquashfs', '-no-xattrs', '-d', str(root_dir), str(in_sqfs)],
            capture_output=True,
            text=True,
            check=False,
        )
        if unsq.returncode != 0:
            raise RuntimeError(f'unsquashfs failed ({unsq.returncode}): {unsq.stderr.strip() or unsq.stdout.strip()}')

        preinstall_dir = root_dir / 'usr' / 'share' / 'oetd' / 'preinstall'
        preinstall_dir.mkdir(parents=True, exist_ok=True)
        dest = preinstall_dir / app_tar_path.name
        shutil.copyfile(app_tar_path, dest)
        os.chmod(dest, 0o644)

        mk = subprocess.run(
            [
                'mksquashfs',
                str(root_dir),
                str(out_sqfs),
                '-comp', comp,
                '-b', str(block_size),
                '-no-xattrs',
                '-all-root',
                '-noappend',
                '-quiet',
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        if mk.returncode != 0:
            raise RuntimeError(f'mksquashfs failed ({mk.returncode}): {mk.stderr.strip() or mk.stdout.strip()}')

        repacked = out_sqfs.read_bytes()
    require(len(repacked) >= 96 and repacked[:4] == SQUASHFS_MAGIC, 'Repacked SquashFS failed magic check')
    return repacked


# ---------------------------------------------------------------------------
# Metadata & ZIP packaging + full round-trip verification
# ---------------------------------------------------------------------------

def build_metadata(
    *,
    reference_zip: Path | None,
    metadata_dir: Path | None,
    profile: str,
    uimage_enc: bytes,
    program_enc: bytes,
) -> dict[str, bytes]:
    require(profile in PROFILES, f'Unknown profile: {profile}')
    require((reference_zip is None) != (metadata_dir is None),
            'Provide exactly one of --reference-zip or --metadata-dir')
    outver, inver = PROFILES[profile]

    if reference_zip is not None:
        with zipfile.ZipFile(reference_zip) as ref:
            raw = {name: ref.read(name) for name in METADATA_MEMBERS}
    else:
        assert metadata_dir is not None
        raw = {name: (metadata_dir / name).read_bytes() for name in METADATA_MEMBERS}

    require(not FORBIDDEN_RE.search(raw['VERSION']),
            'Forbidden U-Boot or bootlogo reference found in input VERSION metadata')

    values: dict[str, bytes] = {}
    for name, value in raw.items():
        value = value.replace(REF_OUTVER, outver)
        value = value.replace(REF_OUTVER_US, outver.replace(b'-', b'_', 1))
        value = value.replace(REF_INVER, inver)
        values[name] = value

    encrypted = {'uimage.bin': uimage_enc, 'program.bin': program_enc}
    for member_name, payload in encrypted.items():
        digest = hashlib.md5(payload, usedforsecurity=False).hexdigest().encode('ascii')
        values['VERSION'], count = re.subn(
            rb'[0-9a-fA-F]{32}([ \t]+' + re.escape(member_name.encode('ascii')) + rb'\b)',
            digest + rb'\1',
            values['VERSION'],
        )
        require(count == 1, f'Expected exactly 1 MD5 entry for {member_name} in VERSION, found {count}')

    require(b'NO_NEED_WRITE_CONFIG_BAK=TRUE' in values['VERSION'],
            'VERSION metadata missing required NO_NEED_WRITE_CONFIG_BAK=TRUE')
    require(not FORBIDDEN_RE.search(values['VERSION']),
            'Forbidden U-Boot or bootlogo reference found in generated VERSION metadata')
    ver_lines = [line for line in values['verinfo.ver'].splitlines() if line.strip()]
    require(len(ver_lines) == 1, f'verinfo.ver must be a single line, found {len(ver_lines)}')
    return values


def verify_package(
    zip_path: Path,
    key: tuple[int, int, int],
    *,
    mode: str,
    expected_kernel: bytes | None = None,
    expected_rootfs: bytes | None = None,
) -> dict:
    """Round-trip verify a packaged stock update ZIP before publication."""
    require(mode in ('full', 'kernel-only'), f'Invalid mode: {mode}')
    with zipfile.ZipFile(zip_path) as zf:
        names = tuple(zf.namelist())
        for name in names:
            require(not FORBIDDEN_RE.search(name.encode('utf-8', errors='replace')),
                    f'Forbidden archive member: {name}')
        require(names == MEMBERS, f'Unexpected archive members: {names}')
        for info in zf.infolist():
            require(info.compress_type == zipfile.ZIP_STORED,
                    f'Member {info.filename} must use ZIP_STORED')
            require((info.flag_bits & 9) == 0,
                    f'Member {info.filename} has forbidden encryption or data-descriptor flag')
        require(zf.testzip() is None, 'ZIP CRC32 verification failed')
        contents = {name: zf.read(name) for name in MEMBERS}

    version_raw = contents['VERSION']
    require(not FORBIDDEN_RE.search(version_raw), 'Forbidden U-Boot or bootlogo reference in VERSION')
    require(b'NO_NEED_WRITE_CONFIG_BAK=TRUE' in version_raw, 'VERSION missing NO_NEED_WRITE_CONFIG_BAK=TRUE')

    md5_entries = re.findall(rb'\b([0-9a-fA-F]{32})[ \t]+([^\s]+)', version_raw)
    require(len(md5_entries) == 2, f'Expected exactly 2 MD5 entries in VERSION, found {len(md5_entries)}')
    seen_md5_members: set[str] = set()
    for expected_md5, member_bytes in md5_entries:
        member = member_bytes.decode('ascii')
        require(member in ('uimage.bin', 'program.bin'), f'Unexpected MD5 target in VERSION: {member}')
        actual_md5 = hashlib.md5(contents[member], usedforsecurity=False).hexdigest().encode('ascii')
        require(actual_md5 == expected_md5.lower(), f'VERSION MD5 mismatch for {member}')
        seen_md5_members.add(member)
    require(seen_md5_members == {'uimage.bin', 'program.bin'}, 'VERSION must cover uimage.bin and program.bin')

    kernel_plain = decode_envelope(contents['uimage.bin'], key)
    kernel_info = validate_uimage(kernel_plain)
    if expected_kernel is not None:
        require(kernel_plain == expected_kernel, 'Decrypted uimage.bin does not match input kernel')

    sparse_plain = decode_envelope(contents['program.bin'], key)
    sparse_info = inspect_sparse(sparse_plain, PROGRAM_PARTITION_BYTES)
    if mode == 'kernel-only':
        require(sparse_info['raw_bytes'] == 0 and sparse_info['preserved_bytes'] == PROGRAM_PARTITION_BYTES,
                'kernel-only mode must preserve entire 304 MiB program partition')
    else:
        require(sparse_info['raw_bytes'] > 0, 'full mode program.bin must contain RAW SquashFS data')
        first_start, first_end = sparse_info['raw_slices'][0]
        raw_payload = sparse_plain[first_start:first_end]
        require(raw_payload[:4] == SQUASHFS_MAGIC, 'RAW chunk in program.bin does not start with SquashFS magic')
        if expected_rootfs is not None:
            require(raw_payload[:len(expected_rootfs)] == expected_rootfs,
                    'Decrypted program.bin RAW SquashFS does not match expected rootfs')

    return {
        'archive_bytes': zip_path.stat().st_size,
        'archive_sha256': hashlib.sha256(zip_path.read_bytes()).hexdigest(),
        'mode': mode,
        'members': list(MEMBERS),
        'kernel': kernel_info,
        'program_sparse': {
            'partition_bytes': sparse_info['partition_bytes'],
            'block_size': sparse_info['block_size'],
            'chunks': sparse_info['chunks'],
            'raw_bytes': sparse_info['raw_bytes'],
            'preserved_bytes': sparse_info['preserved_bytes'],
        },
    }


def pack_stock_update(
    *,
    output: Path,
    mode: str,
    profile: str,
    key: tuple[int, int, int],
    os_tar: Path | None = None,
    kernel_path: Path | None = None,
    rootfs_path: Path | None = None,
    app_tar: Path | None = None,
    reference_zip: Path | None = None,
    metadata_dir: Path | None = None,
) -> dict:
    require(mode in ('full', 'kernel-only'), f'Unsupported mode: {mode}')
    need_rootfs = mode == 'full'

    if os_tar is not None:
        require(kernel_path is None and rootfs_path is None,
                'Cannot combine --os-tar with --kernel or --rootfs')
        kernel_bytes, rootfs_bytes = extract_from_os_tar(os_tar, need_rootfs=need_rootfs)
    else:
        require(kernel_path is not None, 'Provide --os-tar or --kernel')
        kernel_bytes = kernel_path.read_bytes()
        if need_rootfs:
            require(rootfs_path is not None, '--rootfs is required in full mode when not using --os-tar')
            rootfs_bytes = rootfs_path.read_bytes()
        else:
            rootfs_bytes = None

    validate_uimage(kernel_bytes)

    if app_tar is not None:
        require(need_rootfs and rootfs_bytes is not None, '--app-tar is only supported in --mode full')
        rootfs_bytes = inject_app_tar_into_squashfs(rootfs_bytes, app_tar)

    if mode == 'full':
        assert rootfs_bytes is not None
        sparse_bytes = build_full_sparse(rootfs_bytes, PROGRAM_PARTITION_BYTES, SPARSE_BLOCK_SIZE)
    else:
        sparse_bytes = build_preserve_sparse(PROGRAM_PARTITION_BYTES, SPARSE_BLOCK_SIZE)

    uimage_enc = envelope(kernel_bytes, key)
    program_enc = envelope(sparse_bytes, key)
    meta = build_metadata(
        reference_zip=reference_zip,
        metadata_dir=metadata_dir,
        profile=profile,
        uimage_enc=uimage_enc,
        program_enc=program_enc,
    )

    contents = {
        'uimage.bin': uimage_enc,
        'program.bin': program_enc,
        **meta,
    }

    output = output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix='.stock-update-', suffix='.zip', dir=output.parent)
    os.close(fd)
    tmp_path = Path(tmp_name)
    try:
        with zipfile.ZipFile(tmp_path, 'w', compression=zipfile.ZIP_STORED) as zf:
            for name in MEMBERS:
                info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
                info.compress_type = zipfile.ZIP_STORED
                info.external_attr = (stat.S_IFREG | 0o644) << 16
                zf.writestr(info, contents[name])

        report = verify_package(
            tmp_path,
            key,
            mode=mode,
            expected_kernel=kernel_bytes,
            expected_rootfs=rootfs_bytes if mode == 'full' else None,
        )
        os.replace(tmp_path, output)
    except BaseException:
        if tmp_path.exists():
            tmp_path.unlink()
        raise

    report['output'] = str(output)
    report['profile'] = profile
    return report


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    p = argparse.ArgumentParser(description=__doc__)
    src = p.add_argument_group('OS inputs')
    src.add_argument('--os-tar', type=Path, help='Path to oet213h-os.tar containing uImage and rootfs.squashfs')
    src.add_argument('--kernel', type=Path, help='Path to uImage.hi3516cv500')
    src.add_argument('--rootfs', type=Path, help='Path to rootfs.squashfs.hi3516cv500 (required for --mode full)')
    src.add_argument('--app-tar', type=Path, help='Optional L3 app tarball (e.g. photobooth.tar) to preinstall in SquashFS')

    key_grp = p.add_mutually_exclusive_group(required=True)
    key_grp.add_argument('--updater', type=Path, help='Path to stock update_move binary to extract RSA-1024 key')
    key_grp.add_argument('--rsa-key-json', type=Path, help='Path to JSON file containing {"n","e","d"} RSA-1024 key')

    meta_grp = p.add_mutually_exclusive_group(required=True)
    meta_grp.add_argument('--reference-zip', type=Path, help='Path to stock reference ZIP (e.g. QPTS-B2209.3.19.CWE001.200825.zip)')
    meta_grp.add_argument('--metadata-dir', type=Path, help='Directory containing VERSION, matchtable.csv, verinfo.ver')

    p.add_argument('--profile', choices=sorted(PROFILES), default='l08', help='Stock hardware metadata profile (default: l08)')
    p.add_argument('--mode', choices=('full', 'kernel-only'), default='full', help='Package mode (default: full)')
    p.add_argument('--output', type=Path, required=True, help='Output .zip path (written atomically after verification)')
    p.add_argument('--json', action='store_true', dest='as_json', help='Print verification summary as JSON')
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    key = (
        extract_rsa_key_from_updater(args.updater)
        if args.updater is not None
        else load_rsa_key_json(args.rsa_key_json)
    )
    report = pack_stock_update(
        output=args.output,
        mode=args.mode,
        profile=args.profile,
        key=key,
        os_tar=args.os_tar,
        kernel_path=args.kernel,
        rootfs_path=args.rootfs,
        app_tar=args.app_tar,
        reference_zip=args.reference_zip,
        metadata_dir=args.metadata_dir,
    )
    if args.as_json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(f"PACK_STOCK_UPDATE_OK {report['output']}")
        print(f"  profile={report['profile']} mode={report['mode']} bytes={report['archive_bytes']}")
        print(f"  sha256={report['archive_sha256']}")
        print(f"  kernel_bytes={report['kernel']['size']} program_raw_bytes={report['program_sparse']['raw_bytes']} "
              f"program_preserved_bytes={report['program_sparse']['preserved_bytes']}")
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
