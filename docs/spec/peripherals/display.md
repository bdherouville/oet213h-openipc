# Display (`display`)

Status: see [INDEX.md](../INDEX.md).

## Hardware

| Item | Value | Source |
| --- | --- | --- |
| Part / chip | 7" 600×1024 portrait MIPI DSI panel; vendor varies per unit (HOLITECH, YIQING, QIUTIANWEI, RUIFUHUA profiles) | vendor-firmware (stock init.sh, evidence E#display) |
| Bus and address | VO GFX0 at `0x11440000`, MIPI-TX at `0x11270000` | dts; br-ext-oet213h/imported/kernel/oet_fb.c |
| GPIOs | rst_lcd GPIO25 (stock initialises it out-high); ctr_lcd_backlight GPIO67 (out-high) | vendor-firmware (evidence E#gpio-table) |
| Power / enable | stock U-Boot initialises the DSI panel, VO timing and backlight; Linux keeps that state | br-ext-oet213h/imported/kernel/oet_fb.c:3-9 |

## Linux interface

| Item | Value |
| --- | --- |
| Kernel module | `oet_fb.ko` (source `br-ext-oet213h/imported/kernel/oet_fb.c`, built by the platform build) |
| Device node | `/dev/fb1`: 600×1024 ARGB1555, stride 1200, 2 frames (virtual 600×2048), DMA at 0x80800000. `/dev/fb0` is U-Boot's 256×153 simplefb |
| Loaded by | `contrib/oet213h/oet-start.sh:28` (called by `ram-admission-init.sh`) → `insmod /lib/modules/oet_fb.ko` |

## Smoke test

```sh
tools/oet fetch oet-probe /run/oet-probe     # tools/oet-probe, built per its Cargo.toml
tools/oet run "/run/oet-probe fb"            # 8 colour bars; a human checks the panel
```

## Evidence

Fresh boot on 2026-10-24: `tools/oet boot oet213h-ram-media.uImage` (reboot -f, Ctrl-C at autoboot, tftpboot, bootm). The image came from
`make BOARD=oet213h_s543_platform` (`build/oet213h-1792877529-ram`, uImage sha256 `a89cd645…`). Unit `48:ea:63:xx:xx:aa`, boot_id `990ca592-ee73-4731-b8f1-584de5c90589`.
Boot console:

```text
OET_NET mac=48:ea:63:xx:xx:aa
OET_CAMERA_MODULES_READY
OET_VIDEO_MODULES_READY
OET_FB_READY fb1 addr=0x80800000 600x1024 pitch=1200 frames=2 format=argb1555
OET_MEDIA ok
```

Smoke-test output:

```text
OET_PROBE_FB fb1 virtual=600x2048 stride=1200 bpp=16 bytes=2457600 bars=8
```

Observed by the user at the panel: "Barres + bip OK". All 8 bars were visible, in order. (Before this cold boot, the
same test on manually loaded modules was also confirmed: "je vois la mire".)

## oetd

- Kind: output (owns the screen)
- `get`: `{ "width": 600, "height": 1024, "format": "argb1555" }`
- `set`: `test` (also a tap on the tile): the tile area goes white for 1.5 s, then the tiles are redrawn; `get` counts `tests`. oetd draws the tiles on `/dev/fb1` around the camera band
- Screen tile: none; this *is* the screen

## Known limits

- Backlight (GPIO67) and the panel reset are not driven from Linux; they rely on U-Boot's setup (INDEX row `backlight`).
- The alpha blending between fb1 and a VO video layer has not been tested yet; that comes with the camera.
