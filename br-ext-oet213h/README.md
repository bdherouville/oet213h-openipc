# OET-213H platform (Hi3516CV500)

This is the Buildroot external tree for the OET-213H.
- **Hardware:** Hi3516CV500, a 7" 600×1024 portrait MIPI DSI panel (`/dev/fb1`, ARGB1555), GT911 touch and an SC2310 camera.
- **Status:** the port is done (2026-10-25). The supported peripherals are the `enabled` rows of
  [docs/spec/INDEX.md](../docs/spec/INDEX.md).
- **Build:** see [contrib/oet213h/README.md](../contrib/oet213h/README.md).
  The output is a RAM-bootable uImage that starts `oetd`.

| Path | Holds |
| --- | --- |
| `configs/oet213h_s543_platform_defconfig.in` | defconfig template, filled in by `configure_platform.py` |
| `package/oet-s543-*` | kernel modules, the MPP media stack and the ISP, from the verified imports |
| `package/oetd` | the L2 daemon (`../oetd`) |
| `imported/` | reproducible kernel config, patch and DTS fragment, OET drivers, and reference C sources |

Applications live in sibling repositories and use oetd only. No source import, SDK preparation or
offline build writes to the eMMC or to U-Boot. This tree is not an upstream OpenIPC pull request.
