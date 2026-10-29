# oetd UI v1: custom screen layouts and an on-device editor

Layer L2. Status: **implemented, UI v1 complete** (2026-10-26; see "Evidence"). This page is the contract for the implementation and its tests.

## Scope of v1

- **Layout file:** a layout is described in a text file (`ui.conf`) instead of being compiled into oetd. Today's screen becomes the built-in default.
- **Load and save:** oetd loads the layout at boot from the device configuration directory on `oet-data`. It saves it there too.
- **Editor:** a WYSIWYG editor is served by the device (BusyBox httpd). It edits, previews on the real screen, and saves.
- **Runtime API:** the same functions are on `/run/oetd.sock`, so L3 apps can show their own screens.

Out of v1 (some came later, see §2): resizing the video, multiple pages, animations, scripting, TLS, fonts other than the 8×8 one.

v2 scope: the gaps in [ui/INDEX.md](ui/INDEX.md), from the doorbell and photobooth screens. These come
first (v2-P1): tap events to apps (G1), pages (G2), text variables (G3), visibility/enabled (G5),
tap on release (G16), and a first-frame signal (G17). Each gets its own spec before it is
implemented. Device settings other than the UI: [oetd-settings.md](oetd-settings.md).

## Facts this spec relies on

| Fact | Source |
| --- | --- |
| `oet-data` = `/dev/mmcblk0p4` (since the 2026-10-27 flash layout, [oetd-flash.md](oetd-flash.md); `mmcblk0p1` before), ext4, from 724.5 MiB to the end of the eMMC, 2.6 GiB free. It sits after the stock boot, kernel and rootfs regions, so a firmware upgrade that rewrites those regions keeps it | measured, [peripherals/emmc.md](peripherals/emmc.md); [README.md](README.md) "Flash / eMMC layout" |
| `oet-data` still holds the stock application's data (`PassRecord`, `Log`, templates, …) | measured, peripherals/emmc.md |
| RAM image: 13,914,720 B of the 16 MiB that U-Boot accepts | measured 2026-10-25; contrib/oet213h/build_ram_admission.py:121 |
| BusyBox httpd is in the image (`/usr/sbin/httpd` → busybox), with CGI, Basic auth, MD5-crypt passwords, IP ACLs and gzip. `mkpasswd`, `base64` and `head -c` are available too. httpd runs on the device (Evidence, step 4) | reference rootfs `build/oet213h-reference-rootfs.cpio` (`strings bin/busybox`); reproducible/busybox.config:263,357,539,883-899 |
| Socket API: one request line in, one JSON line out; `nc -U` is served by oetd | oetd/src/api.rs; CLAUDE.md |

## 1. Device configuration directory

oetd owns exactly one directory on `oet-data`, `oetd/`, which is the device configuration. Everything oetd persists lives in it, and nothing else on `oet-data` is ever opened for writing.

| Path (under `/run/data/oetd/`) | Content | Mode |
| --- | --- | --- |
| `ui.conf` | the current layout | 0644 |
| `ui.conf.prev` | the layout before the last save (one level of undo) | 0644 |
| `images/<name>.img` | images used by the layout | 0644 |
| `httpd.conf` | the editor's credentials (MD5-crypt) and IP ACL; it exists only once a password has been set | 0600 |

- Names are fixed, except image names, which must match `[a-z0-9_-]{1,32}`. Paths are built only from these names, so no request can reach outside `oetd/`.
- Total size cap: 8 MiB. A write that would exceed it is refused.
- Future device settings (network, …) go in the same directory, as one file per topic.

### Mounting and writing (implemented in oetd, not in a shell script)

1. **At start**, oetd reads the ext4 superblock of the `oet-data` block device (`mmcblk0p4`; `data::part()`), which is read-only access to the block device:
   - offset 1024 + 0x38: `s_magic` = 0xEF53;
   - + 0x3A: `s_state` (bit 1 = clean, bit 2 = errors);
   - + 0x60: `s_feature_incompat` (0x4 = `RECOVER`, the journal needs replay).
   - **Clean** (magic OK, clean, not RECOVER, no errors): `mount -t ext4 -o ro /dev/mmcblk0p4 /run/data`. A read-only mount of a clean ext4 replays nothing and writes nothing. **To verify on the board:** the md5 of the *unmounted* partition is the same before and after a mount/umount cycle. While it is mounted, a read of the block device sees the free-block and free-inode counts that ext4 recomputes in memory (superblock offsets 0x0C and 0x10), so its md5 differs without anything being written.
   - **Otherwise**: `mount -o ro,noload`. Loading still works, but every write is refused with `"oet-data needs journal recovery"` (or `"…has errors"`). oetd never replays the stock journal on its own.
2. **Each write** (save, image, password) runs under one mutex. In order:
   1. `mount -o remount,rw /run/data`;
   2. `mkdir -p oetd` (mode 0755);
   3. write `<name>.tmp`, then `fsync`;
   4. rename the old file to `.prev` (for `ui.conf` only);
   5. rename `.tmp` to the final name, then `fsync` the directory;
   6. `mount -o remount,ro /run/data`.

   If the remount to `ro` fails, the error goes on the console (`OETD storage remount-ro failed`), and the storage tile shows `rw` until a later write succeeds in getting back to `ro`.
3. A power cut during a write leaves either the old file or the new one. Both renames are atomic, and the default ext4 mode is `data=ordered`.
4. The `storage` state gains `"oetd_dir": true|false`, `"writable": true|false` and `"reason"`. The tile shows `ro`, or `rw` during a write.

Board acceptance for the first write ever (the CLAUDE.md flash rule: the user OKs that write in the same turn):
- Before and after the write, run `find /run/data -path /run/data/oetd -prune -o -type f -exec md5sum {} +`. The two lists must be identical.
- The stock data is untouched, and only `oetd/` is new.

## 2. Layout file `ui.conf` (format version 1)

The format is UTF-8 text with one widget per line. Each line is a widget name followed by `key=value` tokens. String values go in double quotes, with the escapes `\"`, `\\` and `\n`.
A `#` starts a comment, and blank lines are ignored. Widgets are drawn in file order, so a later widget is drawn on top.

```text
oetd-ui 1
screen bg=#080a0e
video  x=131 y=0
tile   id=camera x=0 y=0   w=131 h=120 tap="set camera antiflicker cycle"
tile   id=touch  x=0 y=120 w=131 h=120 title="Écran"
value  id=temp field=celsius x=0 y=700 w=200 h=40 size=3 color=#ffffff
label  x=0 y=940 w=600 h=40 text="Sonnez ici" size=3 color=#ffffff align=center
button x=200 y=980 w=200 h=44 text="Appeler" tap="set speaker tone 1000 500"
rect   x=0 y=600 w=600 h=2 color=#343a48
image  x=10 y=610 name=logo
```

| Widget | Required keys | Optional keys (default) | Draws |
| --- | --- | --- | --- |
| `screen` | — | `bg` (#080a0e) | the background outside the video. At most one, before any other widget |
| `video` | `x y`, or `video none` | `w h` (338 600) | the camera band, portrait, scaled to `w×h` (even sizes, at least 64). The camera's 9:16 picture is cropped, centred, to the band's aspect (cover), never stretched: `video x=0 y=0 w=600 h=1024` fills the screen, cutting a little off the sides. `none` hides the band, but the camera pipeline keeps running. Before the first page: every page's band; after a `page` line: that page's own (#6) |
| `tile` | `id x y w h` | `title` (the peripheral name), `tap` | today's tile: the title, the published tile text, and the green "recent" highlight for 1.5 s after a change |
| `value` | `id field x y w h` | `font` (mono), `size` (2), `color` (#ffffff), `align` (left) | one top-level scalar field of `get <id>`, as text. `-` when the field is absent |
| `label` | `text x y w h` | `font` (mono), `size` (2), `color` (#ffffff), `align` (left) | static text |
| `button` | `text tap x y w h` | `font` (mono), `size` (2), `color` (#ffffff), `align` (left), `bg` (#1a1e28), `border` (#343a48), `border_w` (1), `radius` (none: the v1 chamfered box), `checked_bg`, `checked_border`, `checked_color` (the platform green, the text colour) | a tappable label in a box, with anti-aliased round corners when `radius` is given. It shows the checked colours while `checked=` is true and for 150 ms when tapped (#9) |
| `rect` | `x y w h`, and `color` and/or `border` | `border_w` (1 with a border), `radius` (0) | a filled box; with `border` and no `color`, an outline. Round corners are anti-aliased. `radius` and `border_w` are at most half the smaller side (#9) |
| `ink` | `name x y w h` | `color` (#ffffff), `width` (6, 1–64) | a finger-drawing area (#10). A finger that lands on it (topmost visible widget) draws a stroke as it moves, with the app's pen (`ui ink-color`/`ink-width`) or the widget's; oetd draws it, no socket round trip. Strokes are kept in RAM by `name` (20,000 points per name), across pages and layouts, until `ui ink-clear`. Each finished stroke publishes `ink {"name","strokes","seq"}`. Over the video band the strokes are an overlay, like any widget |
| `image` | `name x y` | `w h` | `images/<name>.img`, or the run-time image of that name (`ui image-ram`, #5), which wins. Drawn from the top-left corner, cut at `w×h` (default: the file's size). With `w h` and no file it is a slot that stays empty until the app sends the image |

Text: `font=mono` (default) is an 8×8 font, scaled `size` = 1–8 (8 = 64 px, #8). `font=sans` is Montserrat
Medium (SIL OFL 1.1, `oetd/fonts/OFL.txt`), anti-aliased, with `size` in pixels: 16, 20, 24 (default), 32, 40, 48 or
64 with the same characters as mono, 96 and 128 with digits and ` :!?.,-+%/` only (countdowns). The glyphs are
pre-rasterised by `oetd/fonts/make_sans.py` into `oetd/fonts/sans.bin` (4-bit alpha, 545 KB, 96 KB once xz'd)
and blended into what is under them; over the video band (no colour to blend with) a pixel is drawn from half
coverage. Text wraps between words (a word wider than the box alone is cut), for both fonts. It covers ASCII 0x20–0x7E plus Latin-1 0xA0–0xFF (é, è, à, ç, ô, ü, …; Latin-1 has no €).
The Latin-1 glyphs come from `font8x8_ext_latin`, which is public domain like the current `font8x8_basic`. Lines that do not fit in `h` are dropped. Any other character draws as `?`.

Image format (`.img`): an 8-byte header (`w`, `h` as u32 little-endian), then `w×h` ARGB1555 pixels as u16 LE. Pixels with bit 15 at 0 are transparent.
The editor converts PNG to this format, so the device has no image decoder.

Validation happens when the file is loaded. Any failure rejects the whole file, with `line N: <reason>`:
- The first non-comment line must be exactly `oetd-ui 1`. An unknown widget, an unknown key, a missing required key or a duplicate key is an error.
- Numbers are decimal integers, and every widget lies inside 600×1024. Widgets may overlap the video band: what they draw there is an overlay that video.c puts over every frame (opaque pixels replace the video's; a full-band `rect` is a flash, a big `label` a countdown). Overlays cost CPU per frame only on the rows they cover. A tile is at least 16×26 and a button at least 8×4, so the painter's margins fit; numbers are at most 1024.
- `id` must be an enabled id in `describe`. `field` must be `[a-z_]+`.
- `tap` must be one request of the form `set <id> <value>`, with a known id. It is checked when the file loads; the value is checked by the backend when the tap happens, and a failed tap is logged (`OETD tap error`). A tap never runs a shell.
- Colours are `#rrggbb`, rounded to RGB555 (5 bits per channel), or `#rrggbbaa` with an alpha (#6): a
  translucent colour is blended over what is under it, and over the video band it stays translucent and is
  mixed into every frame by video.c (a dark veil under a button bar, a soft flash). The alpha is kept in eighths
  and the colour in RGB444 while translucent (`sans.rs` `rgba`/`pack`: bit 15 clear, bits 14–12 alpha,
  bits 11–0 colour; 0 = transparent). It applies to `rect` (`color`, `border`), buttons with `radius`, and
  `font=sans` text; the 8×8 font, the v1 chamfered button and `ink` draw the colour opaque. Cost over the video:
  translucent pixels are mixed into every frame (premultiplied once per layout change, composed in a cached row,
  then one copy to fb1). Measured on the board, full-screen video at 29.9 fps, oetd's video thread: no overlay
  1 % user; two opaque bars (600×120 + 520×130) 7 %; the same bars translucent 30 %. Keep veils small, or
  opaque, on pages that must stay light.
- Limits: 64 widgets, 64 KiB per file, 2 MiB of images, and `name` matching `[a-z0-9_-]{1,32}`. Each image must fit on the screen at its position.

Touch: hit-testing goes in reverse drawing order over `tile`, `button` and `ink` only; `rect`, `label`, `value`
and `image` are transparent to touch, so decoration drawn over a button does not block it (2026-10-28; before,
any widget under the finger swallowed the touch). A disabled button or a tile without a `tap` swallows it. A touch while the screen is dark only wakes it, as today.

Redraw: a change in a bound id redraws the screen, as `draw()` does today.

### Built-in default

`oetd/default.ui` describes today's screen in this format. It is compiled in with `include_str!`. Its taps are:
- `camera` → `set camera antiflicker cycle`;
- `status-led` → `set status-led cycle`;
- `buzzer` → `set buzzer beep`;
- `speaker` → `set speaker tone 1000 500`;
- `lights` → `set lights cycle`;
- `backlight` → `set backlight off 3`;
- `display` → `set display test`.

### New `set` values (today these actions exist only as internal functions)

| Request | Behaviour | Replaces |
| --- | --- | --- |
| `set camera antiflicker cycle` | 50 → 60 → off → 50 | `camera::cycle_antiflicker` |
| `set status-led cycle` | the current cycle | `status_led::cycle` |
| `set lights cycle` | off → white → ir → both | `lights::cycle` |
| `set backlight off <s>` | off for `s` seconds (1–60); any touch wakes the screen | `backlight::off_for` |

### Pages, events, variables and states (for apps, 2026-10-26)

These are additions to `oetd-ui 1`: new keys and one new line, so every v1 file stays valid. They
close gaps G1, G2, G3, G5, G16 and G17 of [ui/components-oetd.md](ui/components-oetd.md).

**Pages**
- `page <name>` (`[a-z0-9_-]{1,32}`, unique) starts a page; the widgets after it belong to it.
- Widgets before the first `page` line are on every page (a header, a background).
- `screen` comes before the first page. A `video` line before the first page is every page's band; one after a `page` line (at most one per page) is that page's own, e.g. `video none` on a welcome page and `video x=50 y=0 w=500 h=888` on the framing page, with no layout swap.
- The first page is shown when a layout is installed. A file without `page` lines has one implicit
  page, as in v1.

**Taps.** `tap=` takes one of:
- `set <id> <value>`, as in v1;
- `event <name>` (`[a-z0-9_.:-]{1,64}`): published as
  `OETD event {"name":…,"page":…,"widget":N,"seq":N}`. `seq` grows with every tap, so each tap is a
  new value for `subscribe` clients. Nothing else happens: the app decides what follows;
- `page <name>`: switches to that page on the device, without the app, and publishes
  `OETD page {"name":…}`. The page must exist in the file (checked at load).

**Variables**
- Apps set them with `ui var <name> <text>` (`[a-z0-9_]{1,32}`, at most 1 KiB each, 128 of them).
- `{name}` in a `label` or `button` text is replaced by the variable; an unset variable is empty.
  A brace that does not enclose a valid name is kept as it is.
- Variables survive layout changes, and a change redraws the screen.

**States**
- `show=[!]var` (any widget): the widget is drawn and touchable only while the variable is true.
- `enabled=[!]var` (tile or button with a tap): while false, the widget is drawn halfway to the
  background colour, and a touch on it does nothing (it does not reach the widgets under it).
- `checked=[!]var` (same): while true, the button is drawn with the highlight colours.
- A variable is true when it is set, not empty, and not `0` or `false`. `!` inverts it.

**Touch**
- A press highlights the widget (150 ms flash), and the tap fires on **release**, only if the finger
  is still on the same widget and the layout has not changed. Sliding off cancels.
- A press while the screen is dark only wakes it, as before.

**First frame:** after the first draw of each layout and each page, oetd publishes
`OETD drawn {"gen":N,"page":…}`. An app waits for it before relying on what the screen shows.

**Limits:** 256 widgets per file (was 64).

**Requests** (§4; through the CGI too):

| Request | Reply / effect |
| --- | --- |
| `ui page` | `{"ok":true,"page":"home","pages":["home","more"]}` |
| `ui page <name>` | switch the device to that page; publishes `OETD page` |
| `ui var <name> <text>` | set a variable (text with the JSON escapes, without quotes) |
| `ui vars` | `{"ok":true,"vars":{"name":"…",…}}` |
| `ui render page=<name> <text>` | render that page instead of the first one, with the current variables |

**Editor:** a page selector (the editor shows that page and adds widgets to it), Add page, the
`show`/`enabled`/`checked` keys in the property panel, `event `/`page ` in the tap suggestions, and a
Variables section (list, set).

## 3. Loading at boot

oetd tries these in order and uses the first one that parses:
1. `/run/data/oetd/ui.conf`;
2. `/run/data/oetd/ui.conf.prev`;
3. the built-in default.

When it skips a file, it prints `OETD ui error <path> line N: <reason>` on the console. It also draws the same text in red, at the bottom of the screen, for 10 s.
The console prints `OETD ui source <path|builtin>`. A missing `oetd/` directory is not an error, and nothing is created at boot.

## 4. Socket API additions

Requests stay one line. Layout text and image data are sent escaped: the text with the escapes of oetd's JSON strings (`\n`, `\"`, `\\`, `\uXXXX`), without the surrounding quotes, and the images as base64.

| Request | Reply / effect |
| --- | --- |
| `ui get` | `{"ok":true,"source":"…","saved":true\|false,"text":"…"}`. `saved` is false after a `ui preview` that has not been saved |
| `ui preview <text>` | parse and apply now, in RAM only. On error: `{"ok":false,"line":N,"error":"…"}`, and the screen does not change |
| `ui get prev` | the same reply for `ui.conf.prev` (`"text":null` if it does not exist) |
| `ui reset` | back to the layout loaded at boot |
| `ui save` | write the current layout to `oetd/ui.conf` (§1). Then `{"ok":true}`, or `{"ok":false,"error":"oet-data needs journal recovery"}` |
| `ui images` | `{"ok":true,"images":[{"name":"logo","w":120,"h":40,"bytes":9608}]}` |
| `ui image <name> <base64>` | check the header and size, then write `images/<name>.img` (§1) |
| `ui image-ram <name> [<base64>]` | a run-time image (#5): same `.img` format, kept in RAM only (16 MiB for all of them), never written to oet-data. Every `image name=<name>` redraws with it at once, no layout reload, no page change. Without base64 it is dropped |
| `ui image-delete <name>` | refused while the current layout uses the image |
| `ui ink <name>` | `{"ok":true,"box":[x,y,w,h],"strokes":[{"color":"#rrggbb","width":N,"points":[[x,y],…]},…]}`: points in the widget's coordinates; `box` is the `ink` widget on screen (the visible one, else any), `null` if the layout has none. Screen = box origin + point |
| `ui ink-clear <name>` / `ui ink-undo <name>` | all strokes / the last one |
| `ui ink-color <name> #rrggbb` / `ui ink-width <name> <1-64>` | the pen of the next strokes (the drawn ones keep theirs) |
| `editor password <user> <password>` | write `httpd.conf` (§5) and start or restart httpd. **Socket only:** the CGI refuses it |
| `editor off` | stop httpd and delete `httpd.conf` |

Every `ui` change is published like a state change (`OETD ui {"source":…,"saved":…}`), so `subscribe` clients see it.

## 5. Web editor

Implemented in step 4. The text below is the contract as built. Two changes from the first draft:
- the preview is rendered **on the device** by oetd's own painter, instead of a JS port of the font;
- the files are written by oetd into RAM, instead of being shipped in the image.

### Server

- oetd starts BusyBox `httpd -f -p 80 -r oetd -h /run/oetd/www -c /run/data/oetd/httpd.conf` and
  supervises it: if httpd exits, it is restarted 1 s later. This happens only while `httpd.conf`
  exists, so with no password there is no server. That is the default.
- The two web files (`index.html`, about 25 KiB; `cgi-bin/oetd`) are part of the oetd binary
  (`oetd/www/`, `include_bytes!`). oetd writes them to `/run/oetd/www`, in the RAM rootfs, when the
  editor starts. They are pinned in the platform lock with the rest of oetd's sources.
- The password is set from the serial console or over SSH, never from the CGI:
  `echo "editor password admin <pw>" | nc -U /run/oetd.sock`. The user is `[a-z0-9_]{1,32}`; the
  password is at least 8 characters.
  - `editor off` stops httpd and deletes `httpd.conf`.
  - `editor get` → `{"enabled":…,"running":…,"user":…}`. Changes are published as `OETD editor {…}`.
  - The `running` value published at boot is read just before httpd starts, so it says `false`.
- `httpd.conf` (0600) holds `A:` lines for 10.0.0.0/8, 172.16.0.0/12 and 192.168.0.0/16, then
  `D:*`, then `/:<user>:<md5-crypt>` (BusyBox `mkpasswd -m md5`, password on stdin).
- It is plain HTTP on the LAN: no TLS server is in the image, so the password travels in Basic auth.
  The editor's footer says so.

### CGI `cgi-bin/oetd` (`oetd/www/oetd.cgi`, a shell script)

- POST only. The body is one request line, at most 3 MiB, read with `head -c $CONTENT_LENGTH`. It is
  sent to `/bin/nc -U /run/oetd.sock`, and the reply comes back as `application/json`.
- A body with a newline is refused, so one HTTP request is exactly one socket request.
- Allow-list on the first word: `describe`, `get`, `set`, `ui`, `ssh`, `app`, `update`. Anything else, including
  `editor`, gets `{"ok":false,"error":"not allowed"}`. A host test checks the allow-list line.
- `cgi-bin/upload?app|os` (`oetd/www/upload.cgi`) takes a file as the raw POST body (an app `.tar` up to
  32 MiB, the OS tar up to 48 MiB) into `/tmp`, then sends `app install` or `update os-file` with its path
  ([oetd-update.md](oetd-update.md), #13).

### Requests added for the editor (socket and CGI)

| Request | Reply |
| --- | --- |
| `ui check <text>` | the parser's verdict without applying: `{"ok":true}`, or `{"ok":false,"line":N,"error":…}` |
| `ui render <text>` | the layout drawn by oetd's painter with live data: `{"ok":true,"rle":"<base64>"}`. RLE = (count, pixel) u16 LE pairs over 600×1024 ARGB1555; the video band is 0 (transparent) |
| `ui video` | the camera picture of the band of the page shown, **without** the widgets drawn over it (video.c's band buffer; 2026-10-29: the read-back of `/dev/fb1` showed a running app's whole screen inside the editor's band), every 2nd pixel and row: `{"ok":true,"x":131,"y":0,"w":169,"h":300,"px":"<base64 u16 LE>"}`, or `"px":null` with `video none` |

### Editor (`oetd/www/index.html`, vanilla JS, no framework, no CDN: it works without internet)

- **Canvas:** 600×1024, scaled to the window.
  - The frame comes from `ui render`, so the preview is pixel-exact by construction: same font, same
    wrapping and clipping, same tile look. It is refreshed after each edit and every 1 s, for live
    tile and value data.
  - The camera band shows the `ui video` still, refreshed every 1 s.
  - This is a stopgap: live video for several clients is go2rtc's job ([ui/INDEX.md](ui/INDEX.md)).
- **Checks:** `ui render` carries the parser's verdict, so errors (line N) are exactly the parser's.
  An error disables Preview and Save. A tap target smaller than 48×48 px is a warning only.
- **Editing:**
  - the file is kept line by line; comments and unknown lines are kept as they are;
  - click selects the topmost widget;
  - drag moves on an 8 px grid (Shift: 1 px); the corner handle resizes; arrow keys nudge 1 px;
    Delete removes;
  - property panel: ids from `describe`, fields from a live `get`, taps from a list of known `set`
    values;
  - background, add, duplicate, z-order (Back/Forward), undo/redo (50 steps, Ctrl+Z / Ctrl+Y).
- **Buttons:**
  - Preview: `ui preview`;
  - Save: `ui preview`, then `ui save`;
  - Revert: `ui reset`, then reload;
  - Restore previous: `ui get prev` into the editor;
  - Export/Import: the `.conf` text.
- **Images:** a PNG is converted in the browser (scaled to fit the screen or a max width, RGB555,
  alpha < 50 % → transparent) and sent with `ui image`. The list has a Delete per image.
- **SSH** ([oetd-settings.md](oetd-settings.md)): the state, the stored keys (type, end of the blob,
  comment), a field to paste keys (`ssh key`, one per line), Turn on / Turn off, Remove all keys.
- **On open**, it loads `ui get`, so it always starts from what the device shows.

## 6. Tests (all on the host, with `cargo test`, unless marked board)

1. The parser accepts every sample in `oetd/tests/ui/ok/*.conf` and rejects every one in `bad/*.conf` with the expected `line N` (one file per rule in §2).
2. `default.ui` draws a framebuffer identical to the old `draw()` with the same tile texts: same hash. The old `draw()` is kept only for this test, then removed.
3. Hit-testing: topmost wins, the video does not react, the dark screen only wakes.
4. The superblock check on fixture images: clean, RECOVER, errors, bad magic.
5. The save sequence against a temporary directory: `.tmp` → rename `.prev` → rename, the 8 MiB cap, and image names rejected for path traversal.
6. Editor/engine agreement: by construction, since the editor shows oetd's own render (`ui render`). `api::tests::ui_requests` decodes a `ui render` reply.
7. Board, after a cold boot, with evidence pasted into this page:
   - the built-in layout shows with all taps working;
   - `editor password` starts httpd;
   - a browser on the LAN gets 401 without the password and loads the editor with it;
   - Preview changes the screen;
   - Save, with the user's OK, then the md5 list check of §1;
   - a reboot comes back with the saved layout;
   - a broken `ui.conf` falls back to `.prev` and shows the red error line.

## 7. Order of work

1. Engine: parser, widgets, Latin-1 font, `default.ui`, the new `set` values; tests 1–3. Board: same screen as today.
2. `oet-data` mounting and loading (§1 step 1, §3); test 4. Board: boot with no `oetd/` directory, then with one, written only after the user's OK.
3. Socket API (§4) and the write path; test 5. Board: `ui preview`, `ui save`, reboot.
4. httpd, CGI, editor; test 6. Board: test 7.

Each step is one commit, with the evidence in this page.

## Evidence

Outputs below are dated per step. Those taken before 2026-10-27 show `/dev/mmcblk0p1` for oet-data; it is `mmcblk0p4` since the flash layout ([oetd-flash.md](oetd-flash.md)).

### Step 1: engine (commit 3965170d), 2026-10-25

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 28 of 28.
- `ui::tests::builtin_draws_the_same_pixels_as_the_old_painter`: `default.ui` gives the same framebuffer as the removed static painter, for 3 sets of tile texts.
- `ui::tests::builtin_taps_match_the_old_tiles`: the tap zones are the same on a grid of points across the whole screen.
- `layout::tests::samples_in_tests_ui`: 5 `ok/` and 31 `bad/` samples, each with its expected line number.

ARM binary: 540,160 B (it was 515,544 B).

Board: RAM image `oet213h-ram-oetd.uImage`, boot `90053860`. oetd was replaced while running (SIGTERM, then the new binary from `/run`), so this is **not a fresh boot**.
The image rebuild and cold-boot check come with step 2.
- Socket:
  - `set camera antiflicker cycle` ×3 → 60, off, 50;
  - `set lights cycle` ×4 → back to off;
  - `set backlight off 99` → `{"ok":false,"error":"off 99: expected 1-60 seconds"}`;
  - `set backlight off 2` → `{"ok":true}` at once, then `OETD backlight {"on":true}` 2 s later.
- Taps, with the user at the screen ("l'écran est identique et tout réagit"), console filtered on the tile ids:

```text
OETD touch {"down":true,"x":71,"y":67}
OETD camera {…"antiflicker":60}
OETD touch {"down":true,"x":71,"y":57}
OETD camera {…"antiflicker":0}
OETD touch {"down":true,"x":516,"y":202}
OETD buzzer {"last_beep":1792963878}
OETD touch {"down":true,"x":71,"y":283}          <- rfid tile, no tap: nothing
OETD touch {"down":true,"x":526,"y":57}
OETD status-led {"color":"blue"}
OETD touch {"down":true,"x":559,"y":288}
OETD speaker {"amp":true,"volume_db":0,"level":5656}
OETD touch {"down":true,"x":532,"y":411}
OETD lights {"white":1,"ir":1}
OETD touch {"down":true,"x":551,"y":522}
OETD backlight {"on":false}
OETD touch {"down":true,"x":541,"y":525}
OETD backlight {"on":true}
OETD touch {"down":true,"x":204,"y":966}         <- temp row, no tap: nothing
```

Not covered on the board: the `display` tile (no touch landed in its zone). Its zone is covered by the host tap-zone test.

### Step 2: oet-data mounting and loading, 2026-10-26

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 30 of 30, including `data::tests::superblock_verdicts` (test 4) and `layout::tests::load_falls_back`.

Board: RAM image `oet213h-ram-ui.uImage`, cold boots through `tools/oet boot`.

1. Cold boot, no `oetd/` directory. The stock partition had an unreplayed journal (`RECOVER`):

```text
OETD ui source builtin
OETD storage {"mounted":true,"size_bytes":3199729664,"oetd_dir":false,"writable":false,"reason":"oet-data needs journal recovery"}
/dev/mmcblk0p1 /run/data ext4 ro,relatime,block_validity,delalloc,norecovery,barrier,user_xattr 0 0
```

2. The `ro,noload` mount writes nothing. These are `md5sum /dev/mmcblk0p1` values:
   - mounted: `e3bf4935aa20996ad0d747cdecadf02d`;
   - unmounted: `3a24f3a0b314ac5964d92a34153b9c6b`;
   - unmounted again, after one more mount/umount cycle: `3a24f3a0b314ac5964d92a34153b9c6b`.

   While it is mounted, the superblock differs only at offsets 0x0C and 0x10, the free-block and free-inode counts that ext4 recomputes in memory (`cmp -l`: `13 256 264`, `17 213 221`).

3. The fallback with `oetd/` on a tmpfs over `/run/data`, after an oetd restart (not a fresh boot):

```text
OETD data already mounted at /run/data
OETD ui error /run/data/oetd/ui.conf line 2: unknown widget circle
OETD ui source /run/data/oetd/ui.conf.prev
```

   The bottom framebuffer row (`dd if=/dev/fb1 bs=1200 skip=1020 count=1`) reads `63 e4…` (`rgb555(200,30,30)`, the red line) 4 s after the start, then `21 84…` (the background) 14 s after it.

4. First write to oet-data. The user said the stock partition is no longer needed. The journal was replayed once (`mount -t ext4` rw, then `umount`), and the md5 lists of the 16,508 stock files before and after it are identical (`diff` empty). `oetd/ui.conf` (broken) and `oetd/ui.conf.prev` were written from the shell (`remount,rw`, `printf`, `sync`, `remount,ro`).

5. Cold boot with `oetd/`:

```text
OETD ui error /run/data/oetd/ui.conf line 2: unknown widget circle
OETD ui source /run/data/oetd/ui.conf.prev
OETD storage {"mounted":true,"size_bytes":3199729664,"oetd_dir":true,"writable":true,"reason":null}
/dev/mmcblk0p1 /run/data ext4 ro,relatime,data=ordered 0 0
```

   The user saw the camera band and the `ui.conf.prev` label. After an oetd restart they also saw the red line at the bottom edge, with its white text, for 10 s.

### Step 3: socket API and write path, 2026-10-26

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 33 of 33, including:
- `data::tests::save_sequence` (test 5): `.prev`, no `.tmp` left behind, the 8 MiB cap counting the bytes a write frees;
- `api::tests::ui_requests`: image names `../x`, `a/b`, empty and `UP` refused before any disk access, `ui preview` errors with their line, then `ui get` and `ui reset`;
- `api::tests::decoding`.

ARM binary: 568,944 B (it was 540,160 B).

Board: oetd replaced while running (`tools/oet fetch`, then started from `/run`). The requests were sent from files with `nc -U /run/oetd.sock < file`:

```text
ui get              {"ok":true,"source":"/run/data/oetd/ui.conf.prev","saved":false,"text":"oetd-ui 1\nvideo x=0 y=0\n…"}
ui preview …square  {"ok":false,"line":2,"error":"unknown widget square"}
ui preview <default.ui, temp row replaced by a label "ui save OK">
                    OETD ui {"source":"preview","saved":false}
                    {"ok":true}
ui save             OETD ui {"source":"/run/data/oetd/ui.conf","saved":true}
                    {"ok":true}
                    /dev/mmcblk0p1 /run/data ext4 ro,relatime,data=ordered 0 0
ui image dot <16 B> {"ok":true}
ui images           {"ok":true,"images":[{"name":"dot","w":2,"h":2,"bytes":16}]}
ui image ../x AAAA  {"ok":false,"error":"name ../x: expected [a-z0-9_-]{1,32}"}
ui image bad AAAA   {"ok":false,"error":"not a base64 .img (u32 w, u32 h, w*h ARGB1555 pixels)"}
ui image-delete dot {"ok":true}
ui images           {"ok":true,"images":[]}
```

After the save, `oetd/` held `ui.conf` (896 B, `-rw-r--r--`) and the broken `ui.conf.prev` written in step 2. The md5 list of the stock files before and after `ui save` (`find /run/data -path ./oetd -prune -o -type f`, 16,508 files) is identical.

Cold boot of a rebuilt image (`build/oet213h-1793011689-ram`):

```text
OETD ui source /run/data/oetd/ui.conf
OETD ready
OETD storage {"mounted":true,"size_bytes":3199729664,"oetd_dir":true,"writable":true,"reason":null}
ui get  {"ok":true,"source":"/run/data/oetd/ui.conf","saved":true,…}
```

### Step 4: web editor, 2026-10-26

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 39 of 39, including:
- `editor::tests::cgi_allow_list` (`editor` is not in the CGI allow-list);
- `editor::tests::conf_and_user`;
- `api::tests::decoding` (base64 and RLE);
- `api::tests::ui_requests` (`ui check`, and a `ui render` decoded back to 600×1024 red pixels).

`contrib/oet213h` unittest passes 47, and `tools/test_oet.py` prints `ok`. The image was built through
`configure_platform.py`, which checks the 92 pins of `locks/oet213h-platform.json`.

Board: RAM image `build/oet213h-1793018066-ram`, fresh boot through `tools/oet boot`.

1. httpd starts with the password, and only then (serial console):

   ```text
   editor off                              {"ok":true}     ps | grep -c [h]ttpd → 0
   editor password admin <password>        OETD editor {"enabled":true,"running":true,"user":"admin"}
     httpd -f -p 80 -r oetd -h /run/oetd/www -c /run/data/oetd/httpd.conf
   httpd.conf (0600): A:10.0.0.0/8 A:172.16.0.0/12 A:192.168.0.0/16 D:* /:admin:<md5-crypt>
   /dev/mmcblk0p1 /run/data ext4 ro,relatime,data=ordered 0 0
   ```

2. HTTP from the host (curl), and a browser (headless Chromium through Playwright):

   ```text
   GET /  no auth: 401 · wrong password: 401 · POST /cgi-bin/oetd no auth: 401
   GET /  with auth: 200, 22357 B (first build) · browser: 401 without, 200 with
   POST get temp            {"ok":true,"id":"temp","value":{"celsius":46.7}}
   POST editor off          {"ok":false,"error":"not allowed"}
   POST "get temp\nui save" {"ok":false,"error":"one line only"}
   GET  /cgi-bin/oetd       {"ok":false,"error":"POST only"}
   ```

   The editor opened on the device's layout ("Layout OK"), with live tile values and the camera
   still in the band.

3. Preview, from the browser: the bottom label was selected on the canvas, its text set to
   "Editor OK", then Preview.
   - status "Preview: done";
   - `ui get` → `"source":"preview","saved":false`;
   - the framebuffer rows under the label (`dd if=/dev/fb1 bs=1200 skip=936 count=84 | md5sum`)
     went from `f4ba7214…` to `7cd6c380…`.

4. Save, from the browser:
   - status "Save: done";
   - `ui get` → `"source":"/run/data/oetd/ui.conf","saved":true`;
   - `ui.conf` (815 B, `-rw-r--r--`) contains "Editor OK", and `ui.conf.prev` holds the previous
     layout;
   - the mount is back to `ro`;
   - the md5 list of the stock files (`find /run/data -path ./oetd -prune -o -type f`) is
     identical before and after: 16,508 files, empty `diff`.

5. Fresh reboot: `OETD ui source /run/data/oetd/ui.conf`; `ui get` has `text="Editor OK"`, `saved`
   is true, and the label rows hash to `7cd6c380…` again.

6. Browser, on that fresh boot of the final image, with no password: Chromium refuses the page with
   `net::ERR_INVALID_AUTH_CREDENTIALS` (a 401; headless Chromium has no login prompt), and a request
   without auth gets `401`. With the password: `200`, "Loaded from the device
   (/run/data/oetd/ui.conf, saved)", the label reads "Editor OK", and the camera still is 169×300.

7. The same browser's request context, after another fresh boot:
   - `GET /` without auth → `401`, `WWW-Authenticate: Basic realm="oetd"`;
   - `POST /cgi-bin/oetd` without auth → `401`;
   - `GET /` with the password → `200`, 23,405 B.

8. Stock data across a reboot: the stock md5 list was copied to the host before a fresh reboot, then
   taken again after it. `diff` is empty (16,508 files), and the boot loaded
   `/run/data/oetd/ui.conf` (`saved: true`). With the check at Save (item 4), the stock files are
   unchanged from before the first save to after the last reboot.

Lock: at commit `6dee788d`, all 92 pinned files in the committed tree match
`locks/oet213h-platform.json` (0 mismatched).

The SSH controls of the editor are in [oetd-settings.md](oetd-settings.md).

### Pages, events, variables and states: evidence, 2026-10-26

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 43 of 43. New tests:
- `layout::tests::variables_and_conditions`;
- `layout::tests::pages_visibility_and_disabled_taps`;
- `backend::tests::taps_fire_on_release_inside_the_pressed_widget` (slide-off cancels; event, page
  and generation checks);
- `ui::tests::pages_variables_and_states`;
- `api::tests::ui_requests` (`ui page`, `ui var`, `ui vars`, `ui render page=`);
- 7 new `bad/` samples and `ok/pages.conf`.

Board: RAM image `build/oet213h-1793022190-ram`, fresh boot (`OETD drawn {"gen":1,"page":""}` after
`OETD ready`). Through the CGI: `ui var title Test des pages`, `ui var name Ana`, `ui preview
<tests/ui/ok/pages.conf>`, then `ui page` → `{"ok":true,"page":"home","pages":["home","more"]}`. The
user confirmed the screen ("Test des pages", "Bonjour Ana") and did the taps; a `subscribe` client
logged:

```text
(Sonner disabled: 3 touches at y 842-860)        no event
ui var ring_ok 1
tap Sonner             touch down/up 322,860     event {"name":"ring","page":"home","widget":2,"seq":1}
slide inside, 175→476 at y≈860, release          event {… "seq":2}
slide inside, 133→515 at y≈862, release          event {… "seq":3}
slide out, y 870→634, release at 280,634         (nothing)
tap Plus  223,968                                page {"name":"more"}  drawn {"gen":2,"page":"more"}
tap Retour 265,966                               page {"name":"home"}  drawn {"gen":2,"page":"home"}
```

The pixel at (70,850), inside Sonner, read from `/dev/fb1`, matches the expected value in each state:

| State | Read | Expected |
| --- | --- | --- |
| enabled | `8c65` | #1a1e28 → `8c65` |
| checked (`ringing=1`) | `8568` | highlight → `8568` |
| disabled (`ring_ok=0`) | `8844` | halfway to the background → `8844` |


### 2026-10-28: video size per page, overlays, size 8, run-time images (#5, #6, #8)

Build `5b4ecc6cc2dd` installed on the eMMC, fresh boot. `ui preview` of
`video x=0 y=0 w=600 h=1024`, a `label … size=8 text="{count}"`, a `button` at y=904 and
`image x=150 y=200 w=300 h=300 name=photo`; `ui var count 3`, then `ui image-ram photo <405×720 red>`:
`ui video` → `{"ok":true,"x":0,"y":0,"w":300,"h":512,…}`. The band read back from `/dev/fb1` shows the camera
cropped to the screen (not stretched), the `3`, the button bar and the red slot cut at 300×300 over the
live picture. `get camera` → `"fps":29.9`; `top`: oetd 40.8 % CPU. The same day from `/run`: a page with
`video none` leaves the band area at the background colour (`8421`), an empty slot draws nothing, the
dropped image restores the background, and oet-data stayed `ro` throughout `ui image-ram`.

### 2026-10-28: redraw latency and video CPU (#11)

The draw loop no longer polls every 50 ms: `st.set`, tiles, `ui var|page|image-ram`, a new layout and the
tap highlight wake it (not its own `drawn`); it draws once the changes have stopped for 2 ms (30 ms at most, so a
burst of `ui var` draws once: 73 vars on one connection in 43 ms), draws, and writes only the rows of `/dev/fb1` that
changed (all of them when the band moved). 50 ms stays as the fallback for what changes with time alone.
The band buffer is cached MMZ, invalidated after each TDE job (`HI_MPI_SYS_MmzFlushCache`); the CPU never
writes it. Measured on the board from `/run`, the same script against the installed oetd (`b0238d194bea`)
and the new one (20 `ui page` changes timed to their `drawn` event; `top` on a `video x=0 y=0 w=600 h=1024`
page with a size-8 label and a button over it):

| | page → drawn | oetd CPU, full-screen video | camera |
| --- | --- | --- | --- |
| before | 62 ms | 41.0 % | 30.4 fps |
| after | 21 ms | 8.9 % | 30.4 fps |

The band read back with `ui video` was live and clean before and after `set lights white 1`.

### 2026-10-28: ink (#10) and the redraw cost of rounded boxes (#9)

Build `8964c8238a14` on the eMMC (polled touch, `input0/poll` = 17). A full-screen `ink name=test`; the user drew
strokes with a finger and saw them follow ("smooth"); `ui ink test` → `"box":[22,102,556,756]`, 6 strokes of
21, 4, 4, 4, 1 and 28 points. With the GT911 interrupt instead of polling, reports were lost
(OPEN_QUESTIONS.md "touch: GT911 interrupt").

Rounded boxes first computed an f32 coverage for every pixel; this target has software floating point, so a
photobooth page (192 widgets) cost 1.1–2.5 s of CPU per redraw on `e69afb904fb7` (taps took 3–4 s). Now only the
corner squares are anti-aliased, in integers, and the rest are row fills: the same layout costs ~15 ms of CPU per
redraw (oetd's ticks over 10 `ui page` changes, less its idle rate), 0.2–1.1 ms per page on the host
(`cargo test --release -- --ignored render_cost`).

### 2026-10-29: the cost of a variable change over the video (#12)

The draw loop compares a **view** instead of the variables: per visible widget its index, enabled and checked
state and its text after `{var}` substitution (`ui::view`). A variable nothing visible uses changes no view and
draws nothing. When only the view or a tap flash changed, `ui::dirty` gives the rows of the widgets that appeared,
went or changed, and only those rows are drawn again (`render_rows` into a scratch buffer: a widget that crosses
them is drawn whole, and the rows outside are dropped, so a translucent one is never blended twice). The row
compare, the `/dev/fb1` write and the overlay hand-off to video.c (`oet_video_place(…, r0, r1)`) cover those rows
only; video.c takes the whole band again when it moved. A host test checks that the partial repaint gives the
pixels of a full render (`dirty_rows_repaint_what_a_full_render_draws`).

The issue's measurement, photobooth page `frame` (`video x=0 y=0 w=600 h=1024`, 235 widgets), 36 `ui var` changes
83 ms apart, oetd ticks over 3 s:

| | before (`c4452ddfd968`, #12) | view only (`e7cc719be4aa`) | partial render (`97cc6f7cb9fe`) | rows only end to end (`ae167a2a53b2`) |
| --- | --- | --- | --- | --- |
| idle | 157 | 68 | 70 | 69 |
| `ui var zz` (unused) | 403 | 74 | 78 | 75 |
| `ui var d5` (one 22×22 dot) | 411 | 336 | 169 | 80 |
| `ui var count` (24 dots and the 128 px digit) | | 420 | 247 | 173 |

A dot now costs about 3 ms of CPU (80 − 69 ticks over 36 changes), against about 70 ms before; the camera stays
at 29.9 fps.

### 2026-10-29: `ui video` is the camera, not the screen

Reported by the user: with the photobooth running, the editor's camera band showed the photobooth's whole screen
inside the stock layout. `ui video` read the band back from `/dev/fb1`, where video.c composes the overlay; the
photobooth's band is the whole screen. It now copies video.c's band buffer (the rotated camera picture, before the
overlay) under `place_lock` (`oet_video_grab`). Build `00223005fb78`, photobooth on page `home` (full-screen video
under its title and buttons): `ui video` → `{"ok":true,"x":0,"y":0,"w":300,"h":512,…}`, and the picture decoded from
`px` is the camera alone, no widget in it.
