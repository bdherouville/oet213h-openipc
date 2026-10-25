# oetd screen UI: custom layouts and an on-device editor (spec, not implemented)

Layer L2. Status: **spec**, 2026-10-25. Nothing in this page is implemented yet.

## Where it stands today

The oetd screen is static: everything is compiled into the binary.

| What | Where | Source |
| --- | --- | --- |
| Geometry: video at (131, 0, 338×600), 5 side tiles on each side, 5 full-width rows | `ui.rs` constants `VIDEO`, `SIDE_W`, `SIDE_H`, `ROW_H`, `rect()`, `hit()` | oetd/src/ui.rs:1-55 |
| Colours, font (8×8, ASCII only, ×1/×2), tile look | `ui.rs` constants, `draw()` | oetd/src/ui.rs:13-120 |
| Tile order | `IDS` | oetd/src/backend/mod.rs |
| Tap actions (antiflicker cycle, LED cycle, beep, tone, lights cycle, backlight off 3 s, display test) | `on_touch()` match | oetd/src/backend/mod.rs:78-100 |
| Video position | `BAND_X`, `BAND_W`, `BAND_H` | oetd/csrc/video.c:20-22 |

## Constraints that shape the design

| Constraint | Value | Source |
| --- | --- | --- |
| RAM image size | 13,914,720 B today; U-Boot refuses more than 16 MiB (`CONFIG_SYS_BOOTM_LEN`), so about 2.8 MiB is left | measured 2026-10-25; contrib/oet213h/build_ram_admission.py:121 |
| Layout file size | a few KiB of text, so space is not the issue for layouts. It is for images: a full-screen ARGB1555 bitmap is 1.2 MiB | inferred (600×1024×2) |
| Persistent storage | only `oet-data` (`/dev/mmcblk0p1`, ext4, 2.6 GiB free). It is the stock `data` partition and still holds stock data. Today it is mounted read-only with `noload`, and writes need the user's decision | measured, [peripherals/emmc.md](peripherals/emmc.md) |
| Other storage | USB stick (vfat, `insmod fat.ko vfat.ko` at boot) | measured, [peripherals/usb.md](peripherals/usb.md) |
| Web server | BusyBox `httpd`, with CGI and Basic auth, is already in the image (`/usr/sbin/httpd` → busybox; the strings `cgi-bin/`, `httpd.conf`, `WWW-Authenticate: Basic realm`). Image cost: 0. It has not been run on the device yet | reference rootfs `build/oet213h-reference-rootfs.cpio`, `strings bin/busybox`; reproducible/busybox.config:883,889 |
| Socket client | `nc -U /run/oetd.sock` (oetd multicall) | CLAUDE.md |
| Layering | the layout engine is L2. A layout holds only widgets bound to oetd ids, plus actions that are API request lines, so it carries no app logic. An L3 app can push its own layout at runtime through the same API | CLAUDE.md "Three layers" |

**Feasibility.** The WYSIWYG editor is feasible. The device serves it through BusyBox httpd, and it runs in a browser on the same LAN.
It needs no new binary and no new crate. The parts that cost something are:
- the layout parser and widgets in oetd (≈ 400 lines of Rust, < 50 KiB of binary);
- one HTML file for the editor (≈ 40 KiB);
- one decision: where saves are written (see "Persistence").

## 1. Layout file (`ui.conf`, version 1)

This is a text format with one widget per line, as `key=value` tokens. Strings go in double quotes, and `#` starts a comment.
It is chosen over JSON because oetd only emits JSON, it has no JSON parser, and a line format parses in about 60 lines of std Rust.
It also diffs cleanly, and the editor writes it as easily as JSON.

```text
oetd-ui 1
screen bg=#080a0e
video  x=131 y=0
tile   id=camera     x=0   y=0   w=131 h=120 tap="set camera antiflicker cycle"
tile   id=touch      x=0   y=120 w=131 h=120
label  x=0 y=940 w=600 h=40 text="Sonnez ici" size=3 color=#ffffff align=center
button x=200 y=980 w=200 h=44 text="Appel" tap="set speaker tone 1000 500"
rect   x=0 y=600 w=600 h=2 color=#343a48
image  x=0 y=0 src=logo.bin
```

| Widget | Keys (all coordinates in screen pixels, 600×1024 portrait) | Draws |
| --- | --- | --- |
| `screen` | `bg` | the background of everything except the video |
| `video` | `x`, `y`; or `video none` | the camera band. v1 has a fixed size of 338×600, since VPSS is set up once at start (video.c). Moving it only changes the copy offset |
| `tile` | `id` (an enabled oetd id), `x y w h`, optional `title`, `tap` | today's tile: the title, the published tile text, and the "recent" highlight |
| `label` | `x y w h text size(1–4) color align(left/center/right)` | static text |
| `value` | `x y w h id field size color` | one field of `get <id>` as text, for example `id=temp field=celsius` |
| `button` | `x y w h text tap`, optional `color bg` | a tappable label with a border |
| `rect` | `x y w h color` | a filled rectangle |
| `image` | `x y src` | raw ARGB1555 with an 8-byte header (`w`, `h` as u32 LE), read from the layout directory. The editor converts PNG to this. There is no image decoder on the device |

Rules, each enforced by the parser and covered by a host test:
- The first line must be `oetd-ui 1`. An unknown widget or key is an error, reported with its line number, never silently ignored.
- Every widget must fit inside 600×1024. Widgets must not overlap the video band, because video.c rewrites it 30 times per second.
- `tap` is exactly one API request line (`set <id> <value>`), checked against `describe` when the layout is loaded. A tap never runs a shell command.
- Hit-testing goes in reverse drawing order: the topmost widget wins. Any touch while the screen is dark only wakes it, as it does today.
- Colours are `#rrggbb`, rounded to RGB555. The editor preview applies the same rounding.
- Limits: 64 widgets, 64 KiB per file, 2 MiB of images in total.

**Built-in default.** Today's screen is rewritten as `oetd/default.ui` and compiled in with `include_str!`.
A host test checks that the new engine draws it pixel-identically to today's `draw()` (same framebuffer hash), so the change can be checked without the board.

### API additions needed so that taps are plain `set` lines

Today's tap actions call internal functions. Each one gets a `set` value. Apps need these anyway.

| Tap today | New `set` value |
| --- | --- |
| `camera::cycle_antiflicker` | `set camera antiflicker cycle` |
| `status_led::cycle` | `set status-led cycle` |
| `lights::cycle` | `set lights cycle` |
| `backlight::off_for(3 s)` | `set backlight off 3` |
| buzzer, speaker, display | already `set buzzer beep`, `set speaker tone 1000 500`, `set display test` |

## 2. Loading order at boot

1. `/run/data/oetd/ui.conf`: `oet-data`, mounted `ro,noload` by init at `/run/data`. This is a new init line and an L1 change. Hash-pin it in the lock.
2. `/run/usb/oetd/ui.conf`: the first USB stick, if one is present at boot.
3. The built-in `default.ui`.

The first file that parses is used. If a file fails to parse, oetd uses the next source and prints `OETD ui error <path>:<line> <reason>` on the console.
It also shows the same text in a red line at the bottom of the screen for 10 s. A bad file can never leave the screen black.
Loading only reads: it writes nothing to the eMMC.

## 3. Runtime API (on `/run/oetd.sock`)

The request stays one line, so the layout text travels with `\n` escaped. That is the same escaping oetd already uses in its replies.

| Request | Effect |
| --- | --- |
| `ui get` | `{"ok":true,"source":"/run/data/oetd/ui.conf","text":"…"}` |
| `ui preview <escaped text>` | parse it and apply it at once, in RAM only. On error: `{"ok":false,"line":N,"error":"…"}`, and the screen keeps its current layout |
| `ui reset` | back to the boot layout |
| `ui save` | write the current layout to the persistent store (see "Persistence"). It is refused while no store is writable |
| `ui images` | the list of image files in the layout directory, with sizes |
| `ui image <name> <base64>` | store one converted image in the layout directory; it needs a writable store, like `ui save` |

L3 apps use `ui preview` to show their own screen. This is the generic L2 API to request instead of drawing to `/dev/fb1` themselves.

## 4. Web editor

- **Server:** init starts BusyBox httpd on port 80, but only if `/run/data/oetd/httpd.conf` (or the same file on the USB stick) exists.
  That file holds the Basic-auth line `/:<user>:<password>`. With no file, there is no server: the image ships no default password.
  This is plain HTTP on the LAN. That is acceptable for a bench device; TLS is out of scope (there is no TLS server in the image).
- **Files:** the editor is one file, `index.html` (HTML + CSS + vanilla JS; no framework, no CDN, so it works offline). It ships in the image at `/usr/share/oetd/www/`.
  A copy in `/run/data/oetd/www/` overrides it, so the editor can be updated without a new image.
- **CGI:** `/cgi-bin/oetd` is a 10-line shell script. It passes `QUERY_STRING` (GET) or the request body (POST, read with `head -c $CONTENT_LENGTH`)
  to `nc -U /run/oetd.sock` as one request line, and returns the JSON reply. Only `describe`, `get`, `ui *` and the `set` lines used by taps get through.
  An allow-list in the script enforces this.
- **Editor features:**
  - a 600×1024 canvas, scaled to fit the browser;
  - a palette of the widgets above, filled from `describe`, so only enabled ids can be placed;
  - drag, resize with an 8 px snap grid, and a property panel;
  - live values from `get`, polled every 1 s;
  - pixel-exact preview: the same 8×8 font is embedded as a JS array, colours are rounded to RGB555, and the video area is a hatched placeholder;
  - warnings: a tap target smaller than 48×48 px, overlap with the video, an unknown id;
  - **Preview** (`ui preview`, the real screen updates at once), **Save** (`ui save`), **Reset**, and export/import of the text file;
  - PNG upload: converted in the browser to the `image` format, then sent with `ui image <name> <base64>`. This needs a writable store.
- **Check:** one host test parses every sample layout the editor's test page produces, with the Rust parser, so the two cannot drift.

## 5. Persistence: a decision for the user

| Option | Pros | Cons |
| --- | --- | --- |
| **A. A subdirectory `oetd/` on `oet-data`** (mount `rw` only for the duration of a save, then remount `ro`) | always present, 2.6 GiB free, survives without a stick | it writes the stock partition. A `rw` mount replays the ext4 journal, so the stock data could be damaged if the fs is dirty. The CLAUDE.md flash rule applies, so this needs your explicit OK |
| **B. A USB stick** (`oetd/` on vfat) | no eMMC write at all; the layout is easy to swap from a PC | the stick has to stay plugged in; there is one external port only |
| **C. RAM only** (`ui preview`), pushed at each boot by an L3 app or from the host | no storage question at all | lost at reboot |

Recommendation: **B first** (it is safe and needs no eMMC decision), and **reading** from `oet-data` (option A, read-only) from the start, so that a layout copied there
later works without code changes. Option A writes come only after your explicit OK. They are recorded in OPEN_QUESTIONS.md ("oetd UI persistence").

## 6. Order of work (each step ends with board evidence, as in CLAUDE.md)

1. Engine: the parser, widgets and hit-testing in `ui.rs`, plus `default.ui`; the pixel-identity host test; the new `set` values. Board: same screen as today, all tiles still react.
2. Loading: the init `ro,noload` mount, the three sources, and the error line. Board: a `ui.conf` on a USB stick changes the screen after a cold boot, and a broken one shows the error line and the default screen.
3. Runtime API: `ui get/preview/reset`. Board: `ui preview` through `nc -U` redraws the screen.
4. Editor: httpd started only when `httpd.conf` exists, the CGI allow-list, `index.html`. Board: a browser on the LAN edits a layout, Preview changes the screen, and a wrong password gets 401.
5. Save and images: needs the persistence decision.

## Out of scope for v1

- Resizing the video. It needs a VPSS restart; see the rotation and VB-pool notes in [cleanroom/sdk-cv500.md](cleanroom/sdk-cv500.md).
- Fonts other than 8×8. Accented characters (é, è, à) need a Latin-1 extension of the 8×8 font. That is a small, public-domain addition, needed for French text, so it is
  the first v1.1 item.
- Animations, multiple pages or screens, scripting. A layout is one static page. An app changes pages with `ui preview`.

## Alternatives, if the editor turns out not to be wanted

- **Editor on the host instead of on the device:** the same `index.html`, opened from the repository, talking to the device through `tools/oet run "… | nc -U"` or an SSH tunnel.
  No httpd is needed on the device.
- **Layout pushed by the app:** L3 apps send `ui preview` at start. Nothing is stored on the device.
- **Static per-image layouts:** `default.ui` is selected at build time (a different file per product). That needs a rebuild, but has no runtime surface at all.
