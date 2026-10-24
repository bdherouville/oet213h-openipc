#!/usr/bin/env python3
"""Prepare only the historical S543 ISP trace and deterministic archive recipe.

The historical builder is not recovered by this helper. Source transformations
are checked against the pinned SDK and recorded S543 before/after hashes. No MPI,
calibration, binary SDK components, compilation or target access is performed.
"""
import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
VERSION = '916e7677546120a275cad09a578df35f419293be'
MAKEFILE = 'libraries/isp/Makefile'
REGCFG = 'libraries/isp/arch/hi3516cv500/hal/isp_regcfg.c'
SOURCE_HASHES = {
    MAKEFILE: 'd751d9d3d54da93b41c9384e4e2091bef67c6803e0ca19d1651231ce0692d0ff',
    REGCFG: '4e933d1d52f135805c4d083e10255e7a32ecac612f1575912d2e9f597940a08f',
}
NORMALIZED_REGCFG_SHA256 = '28bcbe67ec763697d6460a9ba6c4b3193e2416c94cce46659e808d9c5ed32971'
TRACED_REGCFG_SHA256 = 'c5517cf3e5e2d13df27af43919c25e1645fa304184466bb968915756bc62d45a'
HISTORICAL_MANIFEST = 'analysis/runs/clean-ota-s543-isp-result.json'
HISTORICAL_RUN = 'analysis/runs/20260922T184923760030Z-build_camera_userspace.json'
REPORT = 's543-isp-preparation.json'


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def trace_source(original):
    if hashlib.sha256(original.encode()).hexdigest() != NORMALIZED_REGCFG_SHA256:
        raise ValueError('S543 normalized ISP source drift')
    anchor = '    awb_reg_usr_cfg = &reg_cfg_info->alg_reg_cfg[i].awb_reg_cfg.awb_reg_usr_cfg;\n'
    insert = '''    static hi_u32 oet_last_gain;
    static hi_bool oet_seen;
    if (!oet_seen || oet_last_gain != awb_reg_dyn_cfg->be_white_balance_gain[0]) {
        printf("OET_ISP_WB_HANDOFF pipe=%d block=%u snap=%u mode=%u dynamic=%u gains=%u,%u,%u,%u\\n",
            vi_pipe, i, isp_ctx->linkage.snap_state, isp_ctx->linkage.snap_pipe_mode,
            (unsigned)reg_cfg_info->cfg_key.bit1_awb_dyn_cfg,
            awb_reg_dyn_cfg->be_white_balance_gain[0], awb_reg_dyn_cfg->be_white_balance_gain[1],
            awb_reg_dyn_cfg->be_white_balance_gain[2], awb_reg_dyn_cfg->be_white_balance_gain[3]);
        fflush(stdout);
        oet_seen = HI_TRUE;
        oet_last_gain = awb_reg_dyn_cfg->be_white_balance_gain[0];
    }
'''
    write_anchor = '    isp_wb_rgain_write(be_reg, be_wb_gain[0]); /* array index 0 */\n'
    write_insert = '''    static hi_u32 oet_written_gain;
    static hi_bool oet_written;
    if (!oet_written || oet_written_gain != be_wb_gain[0]) {
        printf("OET_ISP_WB_WRITE gains=%u,%u,%u,%u\\n", be_wb_gain[0], be_wb_gain[1], be_wb_gain[2], be_wb_gain[3]);
        fflush(stdout);
        oet_written = HI_TRUE;
        oet_written_gain = be_wb_gain[0];
    }
'''
    if original.count(anchor) != 1 or original.count(write_anchor) != 1:
        raise ValueError('S543 ISP trace anchor drift')
    traced = original.replace(anchor, anchor + insert).replace(write_anchor, write_insert + write_anchor)
    if hashlib.sha256(traced.encode()).hexdigest() != TRACED_REGCFG_SHA256:
        raise ValueError('S543 historical ISP trace output mismatch')
    return traced


def prepare(sdk, build_root):
    if sdk.is_symlink():
        raise ValueError('S543 ISP package must not be a symlink')
    sdk, build_root = sdk.resolve(strict=True), build_root.resolve(strict=True)
    if (sdk.parent != build_root or not build_root.is_relative_to((ROOT / 'build').resolve())
            or sdk.name != 'oet-s543-isp-' + VERSION):
        raise ValueError('require native S543 ISP package inside its build directory')
    report_path = sdk / REPORT
    if report_path.exists() or report_path.is_symlink():
        raise ValueError('S543 ISP preparation already exists')
    for relative, expected in SOURCE_HASHES.items():
        path = sdk / relative
        if (path.is_symlink() or not path.resolve(strict=True).is_relative_to(sdk)
                or digest(path) != expected):
            raise ValueError('S543 ISP source drift: ' + relative)
    if any(path.suffix in ('.o', '.a', '.so') for path in (sdk / 'libraries/isp').rglob('*')):
        raise ValueError('S543 ISP must start without compiled objects or libraries')
    makefile = (sdk / MAKEFILE).read_text()
    if makefile.count('$(AR) -rcs ') != 1:
        raise ValueError('S543 ISP archive recipe drift')
    # Match the historical Python universal-newline conversion of the CRLF source.
    traced = trace_source((sdk / REGCFG).read_text())
    (sdk / MAKEFILE).write_text(makefile.replace('$(AR) -rcs ', '$(AR) -rcsD '))
    (sdk / REGCFG).write_text(traced)
    report = {
        'scope': 'Source preparation for ISP only; not the mixed SDK as a whole',
        'source_hashes_before': SOURCE_HASHES,
        'source_hashes_after': {relative: digest(sdk / relative) for relative in SOURCE_HASHES},
        'normalized_regcfg_sha256': NORMALIZED_REGCFG_SHA256,
        'historical_manifest': HISTORICAL_MANIFEST, 'historical_run': HISTORICAL_RUN,
        'historical_builder_recovered': False, 'preparer_sha256': digest(Path(__file__)),
        'awb_trace_only': True, 'deterministic_archive': True,
        'binary_objects_imported': False, 'package_build_run': False,
        'complete_firmware': False, 'board_validated': False,
        'license_scope': 'SDK declares GPL-3.0 at top level; per-file notices are not audited; redistribution disabled',
        'limit': 'No MPI or algorithm library imports, private calibration, worker, startup or hardware validation',
    }
    report_path.write_text(json.dumps(report, indent=2) + '\n')
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--sdk', type=Path, required=True)
    parser.add_argument('--build-root', type=Path, required=True)
    args = parser.parse_args()
    try:
        print(json.dumps(prepare(args.sdk, args.build_root), indent=2))
    except (OSError, ValueError) as error:
        parser.exit(1, f'S543 ISP preparation failed: {error}\n')


if __name__ == '__main__':
    main()
