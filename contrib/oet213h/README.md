# OET213H platform build

This directory builds the CV500 operating-system platform: kernel, modules, framebuffer, media and
ISP. It also composes the RAM-bootable image and prepares the toolchain SDK. Applications live in
their own repositories and consume the SDK; their former tooling is in each repo's `from-openipc/`.

All paths given to these tools must be absolute. Each tool prints a read-only plan by default and
writes only when given `--execute`. Every output directory must be a new, immediate child of
`build/` (or `output-oet213h-sdk-*` for the SDK).

## Baseline

| Component | Version |
| --- | --- |
| OpenIPC | `bc04f303044036041662aa02b0dddf201cb3499c` |
| Buildroot | 2024.02.10, `c9620ac37e658d177821be85b4c9484e71e19710` |
| Linux | 4.9.37, `ed1fe330a28e3a59d6c15627766a68fab5c62c88` |
| OpenHisilicon | `916e7677546120a275cad09a578df35f419293be` |
| Target ABI | ARMv7 Cortex-A7, EABI, glibc, soft-float calling convention |
| Display and touch | `/dev/fb1`, ARGB1555, 600×1024 portrait; GT911 |

Every build input under `br-ext-oet213h/` and `tools/firmware/`, the oetd sources, and the scripts
that go into the image as-is (`contrib/oet213h/{ram-admission-init.sh,oet-start.sh,flash-inittab}`,
`general/overlay/init`, `general/overlay/usr/sbin/sysupgrade`) are listed with their sha256 in
`locks/oet213h-platform.json`. When you edit one of those files, update its hash in the same change.

`make BOARD=oet213h_s543_platform` runs both steps below into a fresh `build/oet213h-<timestamp>-*`.

## Platform build (kernel and modules)

```sh
python3 contrib/oet213h/configure_platform.py --output $PWD/build/oet213h-platform-<name> --execute --build --jobs 6 --cargo $(rustc --print sysroot)/bin/cargo
```

Leave out `--build` to run only `defconfig` and `show-info`. The build is fully offline: the cache
is `build/oet213h-platform-cache/`, filled once by `import_platform.py --cache-archives`. Do not
repeat the import. `--application-external` exists for building an app's Buildroot external tree
against the platform; leave it out for platform builds.

Outputs: `output/images/uImage.hi3516cv500-demb`, the kernel modules, and `platform.json`.

## RAM-bootable image

```sh
python3 contrib/oet213h/build_ram_admission.py \
  --reference-rootfs $PWD/build/oet213h-reference-rootfs.cpio \
  --output $PWD/build/oet213h-ram-<name> --execute
```

This takes the kernel from `--platform` (default `build/oet213h-platform-first`) and the reference rootfs
(sha256 `1e224a7e…`), and replaces only init with `ram-admission-init.sh`. To boot the result,
copy it to `/var/lib/tftpboot/`; then, from U-Boot, `tftpboot 82000000 <host>:<file>; bootm 82000000`.
Booting it is the user's step. Nothing is written to eMMC.
`oet-camera-start` and `oet-video-start` are byte-identical reference copies of the rootfs module-load
scripts (`/usr/sbin/`): the image keeps the cpio's own members, `rewrite()` never replaces an existing one.

## Toolchain SDK

```sh
python3 contrib/oet213h/sdk.py \
  --toolchain-archive /abs/toolchain.hisilicon-hi3516cv500.tgz \
  --go-archive /abs/go-toolchain.tar.gz \
  --output $PWD/output-oet213h-sdk-<name> --execute
```

oetd links with `output-oet213h-sdk-first/bin/arm-openipc-linux-gnueabi-gcc`.

## Not in git

| File | sha256 | Origin |
| --- | --- | --- |
| `build/oet213h-reference-rootfs.cpio` | `1e224a7e80a1b8b5cdfd88b13f1a314a067fbcf1f408bad719fd29565f731d8a` | the private reference rootfs: `build_ram_admission.py` composes the image from it and `oetd.mk` extracts `/opt/oet-camera` from it (`configure_platform.py` refuses to start without it); copy it from the bench host |
| `build/oet213h-platform-cache/` | the 5 archives, each pinned in `locks/oet213h-platform.json` (`archives`) | filled once by `import_platform.py --cache-archives` |
| `build/oet213h-platform-cache/host/` | the 18 host source archives, each pinned in the lock (`host_archives`) | the same import, from the qualified native offline cache |

## Tests

```sh
cd contrib/oet213h && python3 -B -m unittest test_platform test_sdk test_ram_admission
```

## Limits

The OpenHisilicon media archive contains 15 closed module objects, and the toolchains contain
imported binaries. This tree does not establish full source closure or redistribution rights.
