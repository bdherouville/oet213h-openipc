# oetd UI v1: custom screen layouts and an on-device editor

Layer L2. Status: **spec v1**, 2026-10-25. Steps 1 to 3 are implemented (see "Evidence"). This page is the contract for the implementation and its tests.

## Scope of v1

- **Layout file:** a layout is described in a text file (`ui.conf`) instead of being compiled into oetd. Today's screen becomes the built-in default.
- **Load and save:** oetd loads the layout at boot from the device configuration directory on `oet-data`. It saves it there too.
- **Editor:** a WYSIWYG editor is served by the device (BusyBox httpd). It edits, previews on the real screen, and saves.
- **Runtime API:** the same functions are on `/run/oetd.sock`, so L3 apps can show their own screens.

Out of v1: resizing the video, multiple pages, animations, scripting, TLS, fonts other than the 8×8 one.

Left in v1 (2026-10-26): step 4 only (httpd, CGI, editor, test 6, board test 7).

v2 scope: the gaps in [ui/INDEX.md](ui/INDEX.md), from the doorbell and photobooth screens. These come
first (v2-P1): tap events to apps (G1), pages (G2), text variables (G3), visibility/enabled (G5),
tap on release (G16), and a first-frame signal (G17). Each gets its own spec before it is
implemented. Device settings other than the UI: [oetd-settings.md](oetd-settings.md).

## Today (what v1 replaces)

The screen is static. Its geometry, colours, font and tile order are compiled in (oetd/src/ui.rs, `IDS` in oetd/src/backend/mod.rs).
The tap actions are compiled in too (`on_touch()`, oetd/src/backend/mod.rs:78-100). The video position is set by `BAND_X`, `BAND_W`, `BAND_H` (oetd/csrc/video.c:20-22).

## Facts this spec relies on

| Fact | Source |
| --- | --- |
| `oet-data` = `/dev/mmcblk0p1`, ext4, from 724.5 MiB to the end of the eMMC, 2.6 GiB free. It sits after the stock boot, kernel and rootfs regions, so a firmware upgrade that rewrites those regions keeps it | measured, [peripherals/emmc.md](peripherals/emmc.md); [README.md](README.md) "Flash / eMMC layout" |
| `oet-data` still holds the stock application's data (`PassRecord`, `Log`, templates, …) | measured, peripherals/emmc.md |
| RAM image: 13,914,720 B of the 16 MiB that U-Boot accepts | measured 2026-10-25; contrib/oet213h/build_ram_admission.py:121 |
| BusyBox httpd is in the image (`/usr/sbin/httpd` → busybox), with CGI, Basic auth, MD5-crypt passwords, IP ACLs and gzip. `mkpasswd`, `base64` and `head -c` are available too. **httpd has not been run on the device yet** | reference rootfs `build/oet213h-reference-rootfs.cpio` (`strings bin/busybox`); reproducible/busybox.config:263,357,539,883-899 |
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

1. **At start**, oetd reads the ext4 superblock of `/dev/mmcblk0p1`, which is read-only access to the block device:
   - offset 1024 + 0x38: `s_magic` = 0xEF53;
   - + 0x3A: `s_state` (bit 1 = clean, bit 2 = errors);
   - + 0x60: `s_feature_incompat` (0x4 = `RECOVER`, the journal needs replay).
   - **Clean** (magic OK, clean, not RECOVER, no errors): `mount -t ext4 -o ro /dev/mmcblk0p1 /run/data`. A read-only mount of a clean ext4 replays nothing and writes nothing. **To verify on the board:** the md5 of the *unmounted* partition is the same before and after a mount/umount cycle. While it is mounted, a read of the block device sees the free-block and free-inode counts that ext4 recomputes in memory (superblock offsets 0x0C and 0x10), so its md5 differs without anything being written.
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
| `video` | `x y`, or `video none` | — | the camera band, 338×600 fixed in v1. `none` hides the band, but the camera pipeline keeps running |
| `tile` | `id x y w h` | `title` (the peripheral name), `tap` | today's tile: the title, the published tile text, and the green "recent" highlight for 1.5 s after a change |
| `value` | `id field x y w h` | `size` (2), `color` (#ffffff), `align` (left) | one top-level scalar field of `get <id>`, as text. `-` when the field is absent |
| `label` | `text x y w h` | `size` (2), `color` (#ffffff), `align` (left) | static text |
| `button` | `text tap x y w h` | `size` (2), `color` (#ffffff), `bg` (#1a1e28), `border` (#343a48) | a tappable label in a rounded box. It flashes the highlight colour for 150 ms when tapped |
| `rect` | `x y w h color` | — | a filled rectangle |
| `image` | `name x y` | — | `images/<name>.img`, drawn at its own size |

Text: an 8×8 font, scaled `size` = 1–4. It covers ASCII 0x20–0x7E plus Latin-1 0xA0–0xFF (é, è, à, ç, ô, ü, …; Latin-1 has no €).
The Latin-1 glyphs come from `font8x8_ext_latin`, which is public domain like the current `font8x8_basic`. Text wraps at the widget width, and lines that do not fit in `h` are dropped. Any other character draws as `?`.

Image format (`.img`): an 8-byte header (`w`, `h` as u32 little-endian), then `w×h` ARGB1555 pixels as u16 LE. Pixels with bit 15 at 0 are transparent.
The editor converts PNG to this format, so the device has no image decoder.

Validation happens when the file is loaded. Any failure rejects the whole file, with `line N: <reason>`:
- The first non-comment line must be exactly `oetd-ui 1`. An unknown widget, an unknown key, a missing required key or a duplicate key is an error.
- Numbers are decimal integers, and every widget lies inside 600×1024. No widget other than `screen` may overlap the video band, because video.c rewrites it 30 times per second.
- `id` must be an enabled id in `describe`. `field` must be `[a-z_]+`.
- `tap` must be one request of the form `set <id> <value>`, with a known id. It is checked when the file loads; the value is checked by the backend when the tap happens, and a failed tap is logged (`OETD tap error`). A tap never runs a shell.
- Colours are `#rrggbb`, rounded to RGB555 (5 bits per channel).
- Limits: 64 widgets, 64 KiB per file, 2 MiB of images, and `name` matching `[a-z0-9_-]{1,32}`. Each image must fit on the screen at its position.

Touch: hit-testing goes in reverse drawing order, and only `tile` (with a `tap`) and `button` react. A touch while the screen is dark only wakes it, as today.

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
| `ui image-delete <name>` | refused while the current layout uses the image |
| `editor password <user> <password>` | write `httpd.conf` (§5) and start or restart httpd. **Socket only:** the CGI refuses it |
| `editor off` | stop httpd and delete `httpd.conf` |

Every `ui` change is published like a state change (`OETD ui {"source":…,"saved":…}`), so `subscribe` clients see it.

## 5. Web editor

### Server

- oetd starts `httpd -f -p 80 -h /usr/share/oetd/www -c /run/data/oetd/httpd.conf` as a child process. It does so only while `httpd.conf` exists, and restarts httpd if it exits.
  The image ships no password, so out of the box no server is running.
- The first password is set from the serial console or over SSH: `echo "editor password admin <pw>" | nc -U /run/oetd.sock`.
- `httpd.conf` content:
  - `A:` lines for 10.0.0.0/8, 172.16.0.0/12 and 192.168.0.0/16, then `D:*`;
  - `/:<user>:<md5-crypt>`, hashed by oetd through `mkpasswd -m md5`.
- It is plain HTTP on the LAN: no TLS server is in the image, so the password travels in Basic auth. This is acceptable for a bench device and is stated in the editor's footer.
- Files in the image (`/usr/share/oetd/www/`): `index.html.gz` (the editor; httpd serves the `.gz`) and `cgi-bin/oetd`. Budget: ≤ 60 KiB, against the 2.8 MiB of free image space.

### CGI `cgi-bin/oetd` (a shell script, ≤ 20 lines)

- `GET ?q=<url-encoded request>` and `POST` (body = the request, at most 3 MiB, read with `head -c $CONTENT_LENGTH`) both write one line to `nc -U /run/oetd.sock` and return its reply as `application/json`.
- Allow-list on the first word(s): `describe`, `get`, `set`, `ui`. Anything else, including `editor`, gets `{"ok":false,"error":"not allowed"}`. Newlines in the request are refused, so one HTTP request is exactly one socket request.

### Editor (`index.html`, vanilla JS, no framework, no CDN: it works without internet)

- **Canvas:** a 600×1024 canvas, scaled to the browser window. The camera band is a hatched placeholder showing its position.
- **Pixel-exact preview:**
  - the same 8×8 + Latin-1 font is embedded as a JS array, and the editor draws with the same rules (scale, wrap, clipping, tile look);
  - colours are rounded to RGB555;
  - images are drawn from the `.img` data.
- **Palette:** the widgets of §2. For `tile`, `value` and taps, the ids come from `describe`. Field names come from a live `get`. Taps are picked from the `set` values known for that id.
- **Editing:**
  - drag and resize on an 8 px snap grid (Shift to move freely), and arrow keys for 1 px nudges;
  - a property panel, z-order (forward/back), duplicate, delete;
  - undo/redo, 50 steps.
- **Live data:** `value` and `tile` widgets show their real values, from `get` every 1 s.
- **Checks, shown as you edit, with the same rules as the parser:**
  - errors (overlap with the video, off-screen, unknown id) block Preview and Save;
  - a warning (a tap target smaller than 48×48 px) does not.
- **Buttons:**
  - Preview: `ui preview`, the real screen updates;
  - Save: `ui save`;
  - Revert: `ui reset`;
  - Restore previous: `ui get prev`, then load that text into the editor;
  - Export/Import: download or upload the `.conf` text.
- **Images:** a PNG upload is converted in the browser (resize, RGB555 rounding, alpha < 50 % → transparent), then sent with `ui image`.
- **On open**, the editor loads `ui get`, so it always starts from what the device shows.

## 6. Tests (all on the host, with `cargo test`, unless marked board)

1. The parser accepts every sample in `oetd/tests/ui/ok/*.conf` and rejects every one in `bad/*.conf` with the expected `line N` (one file per rule in §2).
2. `default.ui` draws a framebuffer identical to the old `draw()` with the same tile texts: same hash. The old `draw()` is kept only for this test, then removed.
3. Hit-testing: topmost wins, the video does not react, the dark screen only wakes.
4. The superblock check on fixture images: clean, RECOVER, errors, bad magic.
5. The save sequence against a temporary directory: `.tmp` → rename `.prev` → rename, the 8 MiB cap, and image names rejected for path traversal.
6. Editor/engine agreement: `index.html` has a test mode (`#selftest`) that draws `tests/ui/ok/*.conf` and downloads the RGB555 buffers, and the host test compares them with the Rust drawing. This runs by hand in a browser, not in CI.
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
