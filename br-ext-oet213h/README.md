# OET-213H platform (Uniview, HiSilicon hi3516dv300)

Adds the Uniview OET-213H board to OpenIPC: SC2310/SC2232 sensor, hi3516dv300
SoC, eMMC, touch panel, simple framebuffer, USB host and Ethernet.

Contents (additive board/SoC support only):
- `board/uniview/oet213h/*.dts` — device trees (camera I2C, ethernet, mmc, simplefb, touch, usb)
- `board/uniview/oet213h/openipc-ram/*` — kernel/HiFB/MMZ/eMMC/SC2310 platform patches + configs
- `kernel/hi3516dv300-*` — SoC I2C and MMC platform drivers
- `bootloader/` — U-Boot placeholder

Upstream base: OpenIPC/firmware (see repo master).

Remaining before an upstream PR: map these into OpenIPC's `br-ext-chip-hisilicon`
device-config idiom, and provide a device `*_defconfig` that pulls in base
firmware only. Application-layer packages are kept out of this branch entirely
and live on the integration branch.
