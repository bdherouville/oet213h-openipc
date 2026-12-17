#!/usr/bin/env python3
"""Plan by default; configure isolated CV500 Buildroot from OS-owned offline inputs.

--execute runs only defconfig/show-info in a fresh OS build directory. Optional
--build compiles only the Doorbell package when an application external is supplied;
otherwise it builds the native platform packages. No rootfs image/init, service,
bootloader, deployment or device.
Original kernel config is preserved; a recorded derived config omits initramfs.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tarfile

import build_ram_admission as ram
import import_platform as source

ROOT = source.ROOT
EXTERNAL = ROOT / 'br-ext-oet213h'
PROFILE = EXTERNAL / 'configs/oet213h_s543_platform_defconfig.in'
TARGETS = ('linux', 'oet-s543-platform', 'oet-s543-media', 'oet-s543-isp', 'busybox', 'oetd')
# Everything the oetd binary is built from: its sources, the C shims build.rs compiles, and the spec
# table it reads (OETD_SPEC). Host-only tests (oetd/tests/) are not inputs. A new source file goes here.
OETD_INPUTS = (
    'docs/spec/INDEX.md',
    'docs/spec/oetd-apps.md',
    'docs/spec/oetd-ui.md',
    'oetd/Cargo.lock',
    'oetd/Cargo.toml',
    'oetd/build.rs',
    'oetd/csrc/oetd_shim.c',
    'oetd/csrc/video.c',
    'oetd/default.ui',
    'oetd/fonts/OFL.txt',
    'oetd/fonts/make_sans.py',
    'oetd/fonts/sans.bin',
    'oetd/src/api.rs',
    'oetd/src/apps.rs',
    'oetd/src/backend/backlight.rs',
    'oetd/src/backend/button_open.rs',
    'oetd/src/backend/buzzer.rs',
    'oetd/src/backend/camera.rs',
    'oetd/src/backend/display.rs',
    'oetd/src/backend/door_contact.rs',
    'oetd/src/backend/lights.rs',
    'oetd/src/backend/lock.rs',
    'oetd/src/backend/mic.rs',
    'oetd/src/backend/mod.rs',
    'oetd/src/backend/network.rs',
    'oetd/src/backend/rfid.rs',
    'oetd/src/backend/rtc.rs',
    'oetd/src/backend/speaker.rs',
    'oetd/src/backend/status_led.rs',
    'oetd/src/backend/storage.rs',
    'oetd/src/backend/temp.rs',
    'oetd/src/backend/touch.rs',
    'oetd/src/backend/usb.rs',
    'oetd/src/data.rs',
    'oetd/src/editor.rs',
    'oetd/src/ffi.rs',
    'oetd/src/font.rs',
    'oetd/src/http.rs',
    'oetd/src/layout.rs',
    'oetd/src/mcp.rs',
    'oetd/src/main.rs',
    'oetd/src/sans.rs',
    'oetd/src/service.rs',
    'oetd/src/ssh.rs',
    'oetd/src/state.rs',
    'oetd/src/stream.rs',
    'oetd/src/tls.rs',
    'oetd/src/ui.rs',
    'oetd/src/update.rs',
    'oetd/src/wifi.rs',
    'oetd/www/index.html',
    'oetd/www/oetd.cgi',
    'oetd/www/upload.cgi',
    'tools/oet-probe/csrc/cam.c',
    'tools/oet-probe/csrc/camera.c',
    'tools/oet-probe/csrc/mpp_shim.c',
    'tools/oet-probe/csrc/sc2232_mode.h',
    'tools/oet-probe/csrc/sc2310_3a.h',
    'tools/oet-probe/csrc/sc2310_public_mode.h')
# Repository-owned (not imported) package inputs, pinned in the lock like the imported ones. The
# init and flash scripts go into the image as-is (build_ram_admission.py), so an upstream merge
# must not change them silently.
OWN = ('br-ext-oet213h/package/oetd/Config.in', 'br-ext-oet213h/package/oetd/oetd.mk',
       'br-ext-oet213h/package/oet-s543-media/0001-hifb-clamp-proc-write-memset.patch',
       'contrib/oet213h/ram-admission-init.sh', 'contrib/oet213h/oet-start.sh', 'contrib/oet213h/flash-inittab',
       'general/overlay/init', 'general/overlay/usr/sbin/sysupgrade',
       *OETD_INPUTS)
FORBIDDEN = ('BR2_PACKAGE_OET_S543_CAMERA', 'BR2_PACKAGE_OET_S543_UI',
    'BR2_PACKAGE_OET_S543_AV', 'BR2_PACKAGE_OET_S543_WEB', 'BR2_PACKAGE_OET_S543_STORE',
    'BR2_PACKAGE_OET_S543_RUNTIME', 'BR2_PACKAGE_MAJESTIC', 'BR2_PACKAGE_BARESIP_OPENIPC',
    'BR2_PACKAGE_MOSQUITTO', 'BR2_PACKAGE_OET_DOORBELL_WEB', 'BR2_PACKAGE_OET_DOORBELL_YOLO',
    'BR2_PACKAGE_OET_DOORBELL_NNIE', 'BR2_TARGET_UBOOT', 'BR2_TARGET_ROOTFS_INITRAMFS',
    'BR2_TARGET_ROOTFS_CPIO', 'BR2_TARGET_ROOTFS_TAR', 'BR2_TARGET_ROOTFS_SQUASHFS',
    'BR2_STRIP_strip', 'BR2_STRIP_none', 'BR2_LEGACY')
DISABLED = ('WGET', 'GIT', 'HG', 'SVN', 'BZR', 'CVS', 'SCP', 'SFTP', 'CURL')
OMITTED = {
    'buildroot': {
        'board/canaan/k210-soc/rootfs_overlay/init': '/sbin/init',
        'package/skeleton-init-openrc/skeleton/etc/runlevels/default/sysv-rcs': '/etc/init.d/sysv-rcs'},
    'openipc': {'general/overlay/etc/resolv.conf': '/tmp/resolv.conf',
        'general/overlay/root/.ssh': '/etc/dropbear'},
}


def environment(destination):
    return {'PATH': '/usr/bin:/bin:/usr/sbin:/sbin', 'HOME': str(destination / 'home'),
        'TMPDIR': str(destination / 'tmp'), 'LC_ALL': 'C', 'LANG': 'C', 'TZ': 'UTC',
        'SOURCE_DATE_EPOCH': '1789124434', 'CCACHE_DISABLE': '1',
        'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': '/dev/null'}


def verify_git(repository):
    repository = source.canonical(repository)
    commands = (['rev-parse', '--show-toplevel'],
        ['rev-parse', '--verify', source.OPENIPC_REVISION + '^{commit}'])
    expected = (str(repository), source.OPENIPC_REVISION)
    for command, value in zip(commands, expected):
        result = subprocess.run(['/usr/bin/git', '--no-replace-objects', '-C', str(repository), *command],
            env={'PATH': '/usr/bin:/bin', 'GIT_CONFIG_NOSYSTEM': '1', 'GIT_CONFIG_GLOBAL': '/dev/null'},
            text=True, capture_output=True, timeout=15, check=False)
        if result.returncode or result.stdout.strip() != value:
            raise ValueError('Require an explicit OS Git root containing the locked OpenIPC commit')
    return repository


def extract(archive, destination, prefix, kind):
    """Use stdlib safe extraction; omit only pinned upstream absolute symlinks."""
    source.fresh(destination)
    omitted = {}
    with tarfile.open(archive) as bundle:
        names = set()
        for member in bundle.getmembers():
            path = Path(member.name)
            if (path.is_absolute() or '..' in path.parts or member.name in names
                    or not (member.name == prefix or member.name.startswith(prefix + '/'))):
                raise ValueError('Source archive has duplicate members or unexpected top-level prefix')
            names.add(member.name)
        def select(member, directory):
            name = member.name.removeprefix(prefix + '/')
            if name in OMITTED[kind]:
                if not member.issym() or member.linkname != OMITTED[kind][name]:
                    raise ValueError('Known upstream symlink differs')
                omitted[name] = member.linkname
                return None
            return tarfile.data_filter(member, directory)
        destination.mkdir()
        bundle.extractall(destination, filter=select)
    if omitted != OMITTED[kind]:
        raise ValueError('Source archive lacks the expected upstream symlinks')
    return destination / prefix


KERNEL_CONFIG_DELTA = (
    ('CONFIG_INITRAMFS_SOURCE="${BR_BINARIES_DIR}/rootfs.cpio"', 'CONFIG_INITRAMFS_SOURCE=""'),
    ('# CONFIG_MTD_BLOCK2MTD is not set', 'CONFIG_MTD_BLOCK2MTD=y'),
)


def kernel_config(text):
    for anchor, replacement in KERNEL_CONFIG_DELTA:
        if text.splitlines().count(anchor) != 1:
            raise ValueError('Verified kernel configuration anchor changed: ' + anchor)
        text = text.replace(anchor, replacement, 1)
    return text


def values(text):
    return dict(line.split('=', 1) for line in text.splitlines() if line.startswith('BR2_') and '=' in line)


def validate_graph(output, *, application=False):
    config = values((output / '.config').read_text())
    required = {'BR2_arm': 'y', 'BR2_cortex_a7': 'y', 'BR2_ARM_EABI': 'y',
        'BR2_TOOLCHAIN_USES_GLIBC': 'y', 'BR2_SHARED_LIBS': 'y', 'BR2_INIT_NONE': 'y',
        'BR2_LINUX_KERNEL': 'y', 'BR2_PACKAGE_OET_S543_PLATFORM': 'y',
        'BR2_PACKAGE_OET_S543_MEDIA': 'y', 'BR2_PACKAGE_OET_S543_ISP': 'y', 'BR2_PACKAGE_OETD': 'y',
        'BR2_ROOTFS_OVERLAY': '""', 'BR2_ROOTFS_POST_BUILD_SCRIPT': '""',
        'BR2_ROOTFS_POST_IMAGE_SCRIPT': '""'}
    if any(config.get(key) != value for key, value in required.items()):
        raise ValueError('Platform profile lost its native ABI/package/no-startup contract')
    if any(config.get(name) == 'y' for name in FORBIDDEN):
        raise ValueError('A photobooth, backend, image or legacy package was selected')
    if config.get('BR2_PACKAGE_OET_DOORBELL') != ('y' if application else None):
        raise ValueError('Doorbell selection differs from the explicit application external')
    graph = source.read_json(output / 'show-info.log')
    expected = (*TARGETS, 'toolchain', 'toolchain-external-custom')
    if any(name not in graph for name in expected):
        raise ValueError('Native platform dependency graph is incomplete')
    for package in ('oet-s543-platform', 'oet-s543-media'):
        if 'linux' not in graph[package].get('dependencies', []):
            raise ValueError('Framebuffer/media must depend on the native Linux build')
    isp = graph['oet-s543-isp']
    if ('toolchain' not in isp.get('dependencies', []) or isp.get('install_staging') is not True
            or isp.get('install_target') is not True):
        raise ValueError('ISP must stage and install against the native toolchain')
    if any(name in graph for name in ('oet-s543-ui', 'oet-s543-web', 'oet-s543-runtime',
            'oet-s543-camera', 'oet-s543-store', 'oet-s543-av', 'majestic', 'baresip-openipc', 'mosquitto')):
        raise ValueError('Application-neutral platform acquired an application/backend graph')
    if application and ('oet-doorbell' not in graph or
            any(name in graph['oet-doorbell'].get('dependencies', []) for name in ('majestic', 'baresip-openipc', 'mosquitto'))):
        raise ValueError('Doorbell must remain an application-only native package')
    return graph


def preflight(destination, repository, inputs, application_external, cargo):
    destination = source.canonical(destination, exists=False)
    if destination.parent != (ROOT / 'build').resolve() or os.path.lexists(destination):
        raise ValueError('Require a fresh immediate OS/build directory')
    inputs = source.canonical(inputs)
    if inputs != source.INPUTS:
        raise ValueError('Require the OS-owned imported source slot')
    lock = source.read_json(source.LOCK)
    if (lock.get('status') != 'platform_sources_imported_not_built' or lock.get('schema') != 1
            or lock.get('openipc_revision') != source.OPENIPC_REVISION
            or lock.get('photobooth_required_after_import') is not False):
        raise ValueError('Require a completed independent OS platform import')
    expected_files = {str((source.INPUTS / name).relative_to(ROOT)) for name in (*source.RECOVERED, source.PATCH)}
    expected_files.update(str((source.INPUTS / 'reference' / name).relative_to(ROOT)) for name in source.ADAPTER_SOURCES)
    expected_files.update(source.LIVE.values())
    expected_files.update(OWN)
    provenance = lock.get('provenance', {})
    if (set(lock.get('files', {})) != expected_files or set(lock.get('archives', {})) != set(source.ARCHIVES)
            or provenance.get('recovered_bundle_sha256') != source.BUNDLE_SHA256
            or provenance.get('qualified_native_configuration_sha256') != source.NATIVE_CONFIGURATION_SHA256
            or provenance.get('qualified_native_build_sha256') != source.NATIVE_BUILD_SHA256):
        raise ValueError('Platform import lost its exact source inventory or qualified provenance')
    for name, sha in lock['files'].items():
        source.checked(ROOT / source.relative(name), sha)
    for name, pin in source.ARCHIVES.items():
        entry = lock['archives'][name]
        if any(entry.get(key) != value for key, value in pin.items()) or not entry.get('path'):
            raise ValueError('Require all five exact OS-cached archives')
        path = ROOT / source.relative(entry['path'])
        if path.parent != source.CACHE:
            raise ValueError('Archive must remain within its OS-owned fixed cache')
        source.checked(path, pin['sha256'])
    for name, entry in lock.get('host_archives', {}).items():
        path = ROOT / source.relative(entry['path'])
        if (path != source.CACHE / 'host' / source.relative(name)
                or entry.get('provenance') != 'qualified-native-offline-cache'):
            raise ValueError('Host source archive escaped its OS-owned qualified cache')
        source.checked(path, entry['sha256'])
    local = [PROFILE, EXTERNAL / 'Config.in', EXTERNAL / 'external.desc', EXTERNAL / 'external.mk',
        Path(__file__).resolve(), Path(source.__file__).resolve(), source.LOCK]
    application = None
    # oetd (platform) and the Doorbell package both build with the host Rust toolchain.
    if cargo is None:
        raise ValueError('oetd requires --cargo: an absolute toolchain cargo, e.g. $(rustc --print sysroot)/bin/cargo')
    cargo_path = source.canonical(cargo)
    if not cargo_path.is_file() or not os.access(cargo_path, os.X_OK) or not (cargo_path.parent / 'rustc').is_file():
        raise ValueError('--cargo must be an absolute modern Cargo with a sibling rustc')
    # oetd.mk extracts the board's MPP libraries from the reference rootfs, late in the Buildroot build.
    reference = ROOT / 'build/oet213h-reference-rootfs.cpio'
    if not reference.is_file() or source.digest(reference) != ram.REFERENCE_SHA:
        raise ValueError(f'oetd needs {reference} (not in git: contrib/oet213h/README.md) with sha256 {ram.REFERENCE_SHA}')
    if application_external is not None:
        application = source.canonical(application_external)
        if (application / 'external.desc').read_text().splitlines()[0] != 'name: OET_DOORBELL':
            raise ValueError('Only the explicitly named Doorbell external is supported')
        local += [application / name for name in ('external.desc', 'Config.in', 'external.mk',
            'package/oet-doorbell/Config.in', 'package/oet-doorbell/oet-doorbell.mk')]
    hashes = {str(path): source.digest(source.regular(path)) for path in local}
    verify_git(repository)
    return destination, lock, hashes, application, cargo_path


def build_cache(destination, graph, lock, targets):
    """Stage only declared pinned sources; report other prerequisites, never fetch."""
    known = {entry['filename']: entry for entry in lock['archives'].values()}
    missing, copies = [], {}
    required, pending = set(), list(targets)
    while pending:
        name = pending.pop()
        if name in required:
            continue
        if name not in graph:
            raise ValueError('Build target has an undeclared dependency: ' + name)
        required.add(name)
        pending.extend(graph[name].get('dependencies', []))
    for name in sorted(required):
        package = graph[name]
        for download in package.get('downloads', []):
            if all(uri.startswith('local+') for uri in download.get('uris', [])):
                continue
            filename = download.get('source')
            relative = source.relative(package['dl_dir'] + '/' + filename)
            entry = lock.get('host_archives', {}).get(relative.as_posix(), known.get(filename))
            if entry is None:
                missing.append({'package': name, 'path': relative.as_posix()})
                continue
            copies[destination / 'dl' / relative] = (ROOT / entry['path'], entry['sha256'])
    if missing:
        return missing
    for target, (path, sha) in copies.items():
        source.copy_new(path, target, sha)
    return []


def configure(output, *, repository=ROOT, inputs=source.INPUTS,
              application_external=None, cargo=None, execute=False, build=False, jobs=2):
    destination, lock, hashes, application, cargo_path = preflight(
        output, repository, inputs, application_external, cargo)
    if jobs not in range(1, 9) or build and not execute:
        raise ValueError('Require jobs1..8 and --execute for optional --build')
    build_targets = ('oet-doorbell',) if application else TARGETS
    result = {'status': 'platform_configuration_plan_no_writes', 'scope': __doc__,
        'platform_import_sha256': source.digest(source.LOCK), 'local_input_hashes': hashes,
        'commands': [], 'native_targets': list(build_targets),
        'application_external': str(application) if application else None,
        'photobooth_required': False, 'applications_auto_started': False,
        'rootfs_image_created': False, 'complete_firmware': False, 'board_validated': False,
        'source_closure_complete': False, 'device_accessed': False, 'package_builds_run': False,
        'limit': 'Platform/module compilation only; no init or boot image qualification. Closed SDK objects '
            'and binary toolchain imports remain. Camera/audio adapter sources retained but not built/installed.'}
    if not execute:
        return result
    destination.mkdir(mode=0o700)
    report = destination / 'platform.json'
    def record():
        report.write_text(json.dumps(result, indent=2) + '\n')
    record()
    try:
        for name in ('home', 'tmp', 'inputs', 'output'):
            (destination / name).mkdir(mode=0o700)
        archive = destination / 'openipc-git-export.tar'
        with archive.open('xb') as stream:
            completed = subprocess.run(['/usr/bin/git', '--no-replace-objects', '-C', str(repository),
                'archive', '--format=tar', '--prefix=firmware-' + source.OPENIPC_REVISION + '/',
                source.OPENIPC_REVISION], stdout=stream, stderr=subprocess.PIPE,
                env=environment(destination), timeout=30, check=False)
        if completed.returncode:
            raise ValueError('Locked local OpenIPC export failed')
        openipc = extract(archive, destination / 'openipc', 'firmware-' + source.OPENIPC_REVISION, 'openipc')
        br_archive = ROOT / lock['archives']['buildroot']['path']
        buildroot = extract(br_archive, destination / 'buildroot', source.ARCHIVES['buildroot']['archive_first'], 'buildroot')
        result['source_inputs'] = {'openipc': {'kind': 'git-export', 'revision': source.OPENIPC_REVISION,
            'sha256': source.digest(archive)}, 'buildroot': lock['archives']['buildroot']}
        result['adapter_changes'] = []
        for name in ('general/external.mk', 'general/openipc.fragment'):
            path = openipc / name
            text = path.read_text()
            if text.count('$(BR2_EXTERNAL)') != 3:
                raise ValueError('Pinned OpenIPC external adapter source drift')
            before = source.digest(path)
            path.write_text(text.replace('$(BR2_EXTERNAL)', '$(BR2_EXTERNAL_GENERAL_PATH)'))
            result['adapter_changes'].append({'path': name, 'before': before, 'after': source.digest(path)})
        staged = destination / 'inputs'
        for name in (*source.RECOVERED, source.PATCH):
            path = inputs / name
            source.copy_new(path, staged / name, lock['files'][path.relative_to(ROOT).as_posix()])
        source.copy_new(staged / (source.BOARD + 'fb/Makefile'), staged / 'kernel/Makefile',
            source.digest(staged / (source.BOARD + 'fb/Makefile')))
        original_config = staged / (source.BOARD + 'kernel.config')
        platform_config = staged / 'kernel-platform.config'
        platform_config.write_text(kernel_config(original_config.read_text()))
        result['kernel_config_delta'] = {'changed': ['CONFIG_INITRAMFS_SOURCE', 'CONFIG_MTD_BLOCK2MTD'],
            'before_sha256': source.digest(original_config), 'after_sha256': source.digest(platform_config),
            'embedded_initramfs': False, 'original_source_preserved': True}
        for name, package in (('linux', 'linux'), ('toolchain', 'toolchain-external-custom'),
                ('openhisilicon', 'oet-s543-media'), ('openhisilicon', 'oet-s543-isp'), ('busybox', 'busybox')):
            entry = lock['archives'][name]
            path = staged / 'hashes' / package / (package + '.hash')
            path.parent.mkdir(parents=True)
            path.write_text(f"sha256  {entry['sha256']}  {entry['filename']}\n")
        replacements = {'TOOLCHAIN': (ROOT / lock['archives']['toolchain']['path']).as_uri(),
            'LINUX': (ROOT / lock['archives']['linux']['path']).as_uri(),
            'OPENHISILICON': (ROOT / lock['archives']['openhisilicon']['path']).as_uri(),
            'INPUTS': str(staged), 'CARGO': str(cargo_path),
            # oetd's crates (Cargo.lock pins their checksums) come from the host's cargo cache: the build has its own HOME.
            'CARGO_HOME': os.environ.get('CARGO_HOME') or str(Path.home() / '.cargo'),
            'BUSYBOX_FRAGMENT': str(EXTERNAL / 'package/oet-s543-platform/busybox-s543.config')}
        definition = PROFILE.read_text()
        for key, value in replacements.items():
            definition = definition.replace('@' + key + '@', value)
        if '@' in definition:
            raise ValueError('Unresolved platform profile placeholder')
        if application:
            definition += f'\nBR2_PACKAGE_OET_DOORBELL=y\nBR2_PACKAGE_OET_DOORBELL_CARGO="{cargo_path}"\n'
        native_output = destination / 'output'
        defconfig = native_output / 'candidate_defconfig'
        defconfig.write_text(definition)
        externals = str(openipc / 'general') + ' ' + str(EXTERNAL) + (' ' + str(application) if application else '')
        base = ['make', '--no-print-directory', '-C', str(buildroot), 'O=' + str(native_output),
            'BR2_EXTERNAL=' + externals, 'BR2_DEFCONFIG=' + str(defconfig),
            *[name + '=/bin/false' for name in DISABLED]]
        for target in ('defconfig', 'show-info'):
            command = {'argv': [*base, target]}
            result['commands'].append(command)
            with (native_output / (target + '.log')).open('xb') as log:
                command['exit_code'] = subprocess.run(command['argv'], env=environment(destination),
                    stdout=log, stderr=subprocess.STDOUT, timeout=120, check=False).returncode
            record()
            if command['exit_code']:
                raise ValueError('Native platform configuration failed: ' + target)
        graph = validate_graph(native_output, application=bool(application))
        result.update(status='platform_configuration_passed_not_built', graph_count=len(graph))
        result['artifacts'] = {name: source.digest(native_output / name)
            for name in ('.config', 'candidate_defconfig', 'show-info.log')}
        if build:
            missing = build_cache(destination, graph, lock, build_targets)
            result['missing_offline_sources'] = missing
            if missing:
                raise ValueError('Additional native prerequisites need explicit pinned cache inputs; see missing_offline_sources')
            command = {'argv': [*base, 'BR2_DL_DIR=' + str(destination / 'dl'),
                'BR2_DOWNLOAD_FORCE_CHECK_HASHES=y', '-j' + str(jobs), *result['native_targets']]}
            result['commands'].append(command)
            result['package_builds_run'] = True
            result['status'] = 'platform_packages_building'
            record()
            with (destination / 'build.log').open('xb') as log:
                command['exit_code'] = subprocess.run(command['argv'], env=environment(destination),
                    stdout=log, stderr=subprocess.STDOUT, timeout=1800, check=False).returncode
            if command['exit_code']:
                raise ValueError('Offline native platform package compilation failed')
            result['status'] = 'platform_packages_built_not_boot_qualified'
    except BaseException as error:
        result.update(status='platform_configuration_or_build_failed', error=str(error))
        raise
    finally:
        try:
            for name, sha in hashes.items():
                source.checked(Path(name), sha)
            for name, sha in lock['files'].items():
                source.checked(ROOT / name, sha)
            result['source_inputs_unchanged'] = True
        except BaseException as error:
            result.update(status='platform_input_drift_refused', error=str(error), source_inputs_unchanged=False)
            raise
        finally:
            record()
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--openipc-repo', type=Path, default=ROOT)
    parser.add_argument('--inputs', type=Path, default=source.INPUTS)
    parser.add_argument('--application-external', type=Path)
    parser.add_argument('--cargo', type=Path, help='Absolute host toolchain cargo (with sibling rustc) for oetd and the Doorbell package')
    parser.add_argument('--execute', action='store_true')
    parser.add_argument('--build', action='store_true')
    parser.add_argument('--jobs', type=int, default=2)
    args = parser.parse_args()
    print(json.dumps(configure(args.output, repository=args.openipc_repo, inputs=args.inputs,
        application_external=args.application_external, cargo=args.cargo,
        execute=args.execute, build=args.build, jobs=args.jobs), indent=2))


if __name__ == '__main__':
    main()
