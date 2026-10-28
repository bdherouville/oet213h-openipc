#!/usr/bin/env python3
"""Prepare the original S543 media sources inside a native Buildroot package only.

Preserves pinned SDK binary objects; no source-only, firmware or board acceptance.
No compilation, downloads, target access or startup actions are performed.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[2]
VERSION = '916e7677546120a275cad09a578df35f419293be'
MODULES = ('open_osal', 'open_base', 'open_sys_config', 'open_sys',
           'open_openipc_frame_ts', 'open_isp', 'open_vi', 'open_vpss',
           'open_mipi_rx', 'open_tde', 'oet_isp_i2c', 'open_gdc', 'open_chnl', 'open_rc',
           'open_vedu', 'open_h264e', 'open_jpege', 'open_venc', 'open_aio', 'open_acodec',
           'open_ai', 'open_ao')
BINARY_MODULES = ('base', 'sys', 'vi', 'vpss', 'tde', 'gdc', 'chnl', 'rc',
                  'vedu', 'h264e', 'jpege', 'venc', 'aio', 'acodec', 'ai', 'ao')
PATCH = 'tools/firmware/patches/sc2310-linear24/0005-hi3516cv500-sys-config-sc2310-empty-token.patch'
INPUT_HASHES = {
    PATCH: '67cbe4cc8006f1232163780dc67afbded9dd6190b8f057168f67f97c9cc26033',
    'kernel/oet_isp_i2c.c': '437f451b57b9e800948af6370f225a027e1d1954b343c423d0fa79182ec53cef',
    'kernel/oet_isp_i2c_batch.h': 'bcf5a6fd2d7e7f6582f16cf6d0b04ebb03517ea40d4d273b3196d602da32ea3e',
}
SOURCE_HASHES = {
    'kernel/sys_config/hi3516cv500/sys_config.c': '4c741cdf1f1504b626270a2cb638a610c5a394797e39b59c8f574a3c456f0258',
    'kernel/osal/hi3516cv500/osal.c': 'b23eea780cbe2cddfe6c30dac0c56c7dba446eebd2deac1e0d9704be6f79b3e4',
    'kernel/osal/hi3516cv500/mmz/media_mem.c': 'c796af880536e152bc250b8d3b1e3a32b3669c0a9b51851335eb722f38e2f787',
    'kernel/osal/hi3516cv500/mmz/mmz_userdev.c': '38dcaf5514eac9b3e35823498a998b4d9237947f73f7a10f72fe58ac2c0e5ba7',
    'kernel/Kbuild': '06dff0e00717aee5eebe1fba532551701cf8128a0de23fabf9d1b3b82e3b642d',
}


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def checked(root, relative, expected):
    path = root / relative
    if (path.is_symlink() or not path.resolve(strict=True).is_relative_to(root)
            or digest(path) != expected):
        raise ValueError('S543 media source drift: ' + relative)
    return path


def profile27(content):
    """Retain the recovered builder's restricted sensor0 and register lifecycle."""
    replacements = {
        '    i2c1_pin_mux();\n': '', '    i2c6_pin_mux();\n': '',
        '    sys_writel(g_reg_iocfg_base + 0x0060, 0x662);\n': '',
        '    sys_writel(g_reg_iocfg_base + 0x0064, 0x672);\n': '',
        '    ampunmute();\n': '', '    set_ddr_axi_qos();\n': '',
        '    set_ddr_qos_buf();\n': '',
        '    ret = validate_sensor_list(sensor_list);':
            '    if (cmos_yuv_flag != 0 || online_flag != 0 ||\n'
            '        strcmp(chip_list, "hi3516cv500") != 0 ||\n'
            '        strcmp(sensor_list, "sns0=" SC2310_LINEAR_1080P25_RAW12_24M) != 0)\n'
            '        return -1;\n    ret = validate_sensor_list(sensor_list);',
    }
    for before, after in replacements.items():
        if content.count(before) != 1:
            raise ValueError('SC2310 profile source drift: ' + before)
        content = content.replace(before, after)
    start = content.index('int pinmux(')
    end = content.index('void sensor_bus_pin_mux(', start)
    content = content[:start] + '''int pinmux(char *s, int cmos_yuv_flag)
{
    (void)s;
    (void)cmos_yuv_flag;
    i2c0_pin_mux();
    sensor_cfg_mux();
    vi_mipi_rx_mux();
    return 0;
}

''' + content[end:]
    start = content.index('int hi_sysconfig_init(')
    end = content.index('void hi_sysconfig_exit(', start)
    init = content[start:end]
    if init.count('    return 0;') != 1:
        raise ValueError('Unexpected sys_config init return')
    content = content[:start] + init.replace('    return 0;', '    return ret;') + content[end:]
    groups = {'crg': (0xa0, 0xf0, 0xf4, 0xf8, 0xfc, 0x100, 0x1b8),
              'misc': (0, 0x18, 0x34, *range(0x80, 0xa0, 4)),
              'iocfg': (0x74, 0x78, 0x6c, 0x70, 0x28, 0x2c, 0x30, 0x34,
                        0x38, 0x3c, 0x18, 0x1c, 0x20, 0x24)}
    addresses = [f'g_reg_{group}_base + {offset:#x}'
                 for group, offsets in groups.items() for offset in offsets]
    resident = 'static unsigned int oet_saved_regs[32];\nstatic int oet_saved_valid;\nstatic void oet_save_regs(void)\n{\n'
    resident += ''.join(f'    oet_saved_regs[{i}] = sys_read({address});\n' for i, address in enumerate(addresses))
    resident += '    oet_saved_valid = 1;\n}\nstatic void oet_restore_regs(void)\n{\n    int mismatches = 0;\n    if (!oet_saved_valid) return;\n'
    resident += ''.join(f'    sys_writel({addresses[i]}, oet_saved_regs[{i}]);\n' for i in reversed(range(len(addresses))))
    resident += ''.join(f'    if ((unsigned int)sys_read({address}) != oet_saved_regs[{i}]) mismatches++;\n' for i, address in enumerate(addresses))
    resident += '    osal_printk("OET_SYSCFG_RESTORED mismatches=%d\\n", mismatches);\n    oet_saved_valid = 0;\n}\n\n'
    for before, after in {
        'int hi_sysconfig_init(': resident + 'int hi_sysconfig_init(',
        '    pinmux(chip_list, cmos_yuv_flag);': '    oet_save_regs();\n    pinmux(chip_list, cmos_yuv_flag);',
        'end:\n    hi_exit_unmap_comm_reg();': 'end:\n    if (ret != 0) { oet_restore_regs(); hi_exit_unmap_comm_reg(); }',
        'void hi_sysconfig_exit(void)\n{': 'void hi_sysconfig_exit(void)\n{\n    oet_restore_regs();',
        '*clock = 0x4; /* documented sensor-clock selector: 24 MHz */':
            '*clock = 0xA; /* documented sensor-clock selector: 27 MHz */',
    }.items():
        if content.count(before) != 1:
            raise ValueError('SC2310 lifecycle/clock source drift: ' + before)
        content = content.replace(before, after, 1)
    return (content.replace('sc2310_linear24_profile', 'sc2310_linear27_profile')
            .replace('SC2310_LINEAR_1080P25_RAW12_24M', 'SC2310_LINEAR_1080P25_RAW12_27M')
            .replace('sc2310_linear_1080p25_raw12_24m', 'sc2310_linear_1080p25_raw12_27m'))


def prepare(sdk, inputs, build_root):
    sdk, inputs, build_root = (path.resolve(strict=True) for path in (sdk, inputs, build_root))
    if (sdk.parent != build_root or not build_root.is_relative_to(ROOT / 'build')
            or sdk.name != 'oet-s543-media-' + VERSION):
        raise ValueError('require the native S543 media package inside its build directory')
    report = sdk / 's543-media-preparation.json'
    if report.exists() or report.is_symlink():
        raise FileExistsError(report)
    for relative, expected in INPUT_HASHES.items():
        checked(inputs, relative, expected)
    for relative, expected in SOURCE_HASHES.items():
        checked(sdk, relative, expected)
    for name in ('oet_isp_i2c.c', 'oet_isp_i2c_batch.h'):
        if (sdk / 'kernel' / name).exists() or (sdk / 'kernel' / name).is_symlink():
            raise FileExistsError(sdk / 'kernel' / name)
    blobs = {}
    for name in BINARY_MODULES:
        relative = f'kernel/obj/hi3516cv500/hi_{name}.o'
        path = sdk / relative
        if path.is_symlink() or not path.resolve(strict=True).is_relative_to(sdk):
            raise ValueError('unsafe SDK binary input: ' + relative)
        blobs[relative] = digest(path)
    subprocess.run(['patch', '--binary', '--fuzz=0', '-p1', '-d', str(sdk),
                    '-i', str(inputs / PATCH)], check=True, capture_output=True, text=True)
    path = sdk / 'kernel/sys_config/hi3516cv500/sys_config.c'
    path.write_text(profile27(path.read_text()))
    for relative, counts in {
        'kernel/osal/hi3516cv500/osal.c': (0, 1, 1),
        'kernel/osal/hi3516cv500/mmz/media_mem.c': (3, 5, 4),
        'kernel/osal/hi3516cv500/mmz/mmz_userdev.c': (0, 1, 1),
    }.items():
        path = sdk / relative
        text = path.read_text()
        tokens = ('__initdata ', '__init ', '__exit ')
        if tuple(text.count(token) for token in tokens) != counts:
            raise ValueError('OSAL lifetime source drift: ' + relative)
        for token in tokens:
            text = text.replace(token, '')
        path.write_text(text)
    for name in ('oet_isp_i2c.c', 'oet_isp_i2c_batch.h'):
        shutil.copyfile(inputs / 'kernel' / name, sdk / 'kernel' / name)
    kbuild = sdk / 'kernel/Kbuild'
    includes = ('include/hi3516cv500', 'include/hi3516cv500/adapt', 'osal/hi3516cv500',
                'isp/arch/hi3516cv500/ext_inc', 'isp/arch/hi3516cv500/include',
                'isp/arch/hi3516cv500/mkp/include')
    kbuild.write_text(kbuild.read_text() + '\n# Original S543 subset; one modpost owns media and bridge symbols.\n'
                     + 'obj-m := ' + ' '.join(name + '.o' for name in MODULES) + '\n'
                     + 'CFLAGS_oet_isp_i2c.o += -Dhi3516cv500 -DUSER_BIT_32 -DKERNEL_BIT_32 -D_GNU_SOURCE '
                     + ' '.join('-I$(src)/' + name for name in includes) + '\n')
    evidence = {'modules': list(MODULES), 'sensor_clock_mhz': 27,
                'source_hashes_before': SOURCE_HASHES,
                'source_hashes_after': {name: digest(sdk / name) for name in SOURCE_HASHES},
                'staged_input_hashes': INPUT_HASHES, 'binary_objects': blobs,
                'complete_firmware': False, 'board_validated': False, 'source_only': False,
                'provenance_limit': 'Original SDK wrappers link sixteen pinned proprietary objects; '
                    'native Kbuild .cmd files and Module.symvers remain in this package. '
                    'Source-only closure, runtime and hardware acceptance are not established.'}
    with report.open('x') as stream:
        stream.write(json.dumps(evidence, indent=2) + '\n')
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('sdk', 'inputs', 'build-root'):
        parser.add_argument('--' + name, required=True, type=Path)
    args = parser.parse_args()
    try:
        print(prepare(args.sdk, args.inputs, args.build_root))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f'S543 media preparation failed: {error}\n')


if __name__ == '__main__':
    main()
