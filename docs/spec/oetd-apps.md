# oetd apps

Layer L2. Status: **spec + implemented, verified on the board**, 2026-10-26.

An app is a program, its screen and its web app, installed on the device. It reuses the whole
platform: it talks to oetd over `/run/oetd.sock` (`get`, `set`, `ui …`, `stream …`, `subscribe`), owns
the screen while it runs, and is served by the editor's httpd. Its code lives in its own repository
(L3); this page is the platform side.

## 1. What an app is

A directory, delivered as the directory itself or as a `.tar` (one top directory is allowed):

| Path | Content |
| --- | --- |
| `app.conf` | the manifest, required |
| the program named by `exec` | any executable: a shell script, or an ARMv7 glibc binary |
| `ui.conf` | optional: its screen, format `oetd-ui 1` with pages, events and variables ([oetd-ui.md](oetd-ui.md) §2) |
| `images/<name>.img` | optional: images its `ui.conf` uses |
| `www/` | optional: its web app, served at `/apps/<name>/` |

`app.conf` is `key=value` lines, with `#` comments:

| Key | Rule |
| --- | --- |
| `name` | required, `[a-z0-9_-]{1,32}`; the install directory |
| `exec` | required, a path inside the app (no `/` at the start, no `..`, no hidden component) |
| `version` | optional, free text (`0` by default) |
| `needs` | optional, comma-separated oetd ids; each must be in `describe` |

Any other key is refused, so a typo is caught at install.

## 2. On the device

- Installed apps live in `oet-data/oetd/apps/<name>/`. This area has its own **64 MiB** cap, apart from
  `oetd/` (8 MiB) and `oetd/services/` (64 MiB), and is written through `data::with_rw` like every
  oetd write.
- **Install** (`app install <path>`):
  1. `<path>` (a directory, or a `.tar` read with BusyBox `tar`) is unpacked into
     `/tmp/oetd-app-install`.
  2. It is checked **before anything is written**: `app.conf`, the `exec` file present, `ui.conf`
     parsed (its line errors are reported), at most 512 files, file names as for `exec`, no symlinks.
  3. The old version, if any, moves to `apps/.prev/<name>/` (the one before is dropped) and every file is
     written. Mode is 0755 for files with an exec bit, 0644 otherwise. A failed write puts the old version
     back. The app's data (`apps-data/<name>/`) is not touched.
  4. If the app was the one running, it is stopped before the write and started again after (#13).
- **Rollback** (`app rollback <name>`): swaps `apps/<name>/` with `apps/.prev/<name>/`, so a second rollback
  undoes the first; the running app is restarted. `app list` says `"prev":true` when there is one.
- **One app runs at a time.** `app start <name>`:
  - stops the running one;
  - puts its `ui.conf` on screen (`ui get` → `"source":"app:<name>"`);
  - runs `exec` with cwd = the app directory, env `OETD_SOCK=/run/oetd.sock` and `OETD_APP=<name>`,
    in **its own process group**;
  - saves its name in `oetd/app.active`, so the app starts again at boot.
- **Supervision:**
  - On any exit, the whole process group is signalled, so a pipeline the app left behind does not
    keep acting on events.
  - Exit code 0 means the app finished: the platform screen comes back.
  - Any other exit restarts it 2 s later.
  - stdout and stderr go to the console (`OETD app <name>: <line>`) and to a 200-line ring
    (`app logs`).
- **`app stop`:** SIGTERM to the process group, the boot layout back on screen (`layout::source(true)`),
  and `app.active` removed.
- **Web app:** the editor's httpd serves `/run/oetd/www`, and `/run/oetd/www/apps/<name>` is a symlink
  to the app's `www/`. The same password protects it (401 without), and the same CGI
  (`/cgi-bin/oetd`) is its API. The links are remade when the editor starts and after
  install/remove.
- **Messages between an app and its web app** (CGI can't stream, so the web side polls):
  - `app msg <name> app <text>` → published as
    `OETD app_msg {"name":…,"to":"app","seq":N,"msg":…}`; the app reads it on its `subscribe`
    connection.
  - `app msg <name> web <text>` → the same with `"to":"web"`; the web app reads it with
    `app msgs <name> web <after seq>`, which returns the current `seq` and the newer messages.
  - The last 200 messages are kept, 64 KiB each at most. The text uses the `ui` escapes.
- State: `OETD app {"active":<name>|null,"pid":N|null}`.
- **App data (#7).** An app keeps its own files (settings, small media) in `oet-data/oetd/apps-data/<name>/`,
  written only by oetd through `app data` (own **16 MiB** cap, `data::with_rw`, `.tmp` + fsync + rename).
  They survive reboots and app updates, are readable as plain files there, and go with `app remove`.
  File names: `[A-Za-z0-9_.-]{1,64}`, no leading dot, no directories.
- **USB media (#7).** `set usb mount` mounts the first stick's first partition (else the whole disk), **vfat
  or ext4 only, always with an explicit `-t`**, rw with `noexec,nosuid,nodev,noatime`, at
  `/run/usb/<partition>`; `get usb` shows it as `"mount"` per device. `set usb unmount` flushes and
  unmounts. A stick pulled out while mounted is let go (`umount -l`). Large media go there.
  Never `mount` a block device without `-t` on this board: BusyBox autodetect reaches yaffs, which mounts
  the eMMC `rootfs` MTD read-write instead (it overwrote the installed rootfs on 2026-10-28).
- To install an app from USB, `set usb mount` and pass the directory or `.tar` path under `/run/usb/`.

## 3. Requests (socket and editor CGI)

| Request | Reply / effect |
| --- | --- |
| `app list` | `{"ok":true,"apps":[{"name","version","needs":[…],"web":"/apps/<name>/" or null,"active","prev"}]}` |
| `app install <dir or .tar>` | §2; `{"ok":false,"error":…}` names what is wrong |
| `app start <name>` / `app stop` | §2 |
| `app remove <name>` | stops it if it runs, deletes `apps/<name>/`, its previous version and its data |
| `app rollback <name>` | §2 |
| `http get\|post\|put <https-url> <file or -> [<headers>]` | an HTTPS request made by oetd (#15), so an app needs no TLS code: `<file>` is the body, streamed with its length (`-` = none; `get` takes none); `<headers>` are `Name: value` lines in the `ui` escapes (`\n` between them). Reply `{"ok":true,"status":N,"body":"<first 64 KiB, as text>"}`. `https://` only, the certificate checked against Mozilla's roots built into oetd; an `Authorization` header is dropped on a redirect. Socket only (not the editor CGI, not MCP). Uploading a 10 MB file takes one socket connection for its whole duration |
| `app logs <name>` | `{"ok":true,"lines":[…]}` |
| `app msg <name> app\|web <text>` | §2 |
| `app msgs <name> app\|web <after seq>` | `{"ok":true,"seq":N,"msgs":[{"seq","msg"}…]}` |
| `app data <name> put <file> <base64>` | write `apps-data/<name>/<file>` (§2) |
| `app data <name> get <file>` | `{"ok":true,"base64":"…"}` |
| `app data <name> list` | `{"ok":true,"dir":"/run/data/oetd/apps-data/<name>","files":[{"file","bytes"}…]}` |
| `app data <name> delete <file>` | a file that is not there is fine |

The editor has an Apps section: the list with start, rollback, remove, logs and a link to each web app;
upload and install a `.tar` from the browser ([oetd-update.md](oetd-update.md)); install from a path; stop.

## 4. The hello test app (`oetd/tests/apps/hello/`)

The smallest app that uses every piece. It is also the example to copy.

- `hello.sh` sets `count` and `said`, then reads its `subscribe` stream:
  - each `hello.tap` event → `count+1` on screen, and `app msg hello web {"taps":N}`;
  - each message to the app → shown as `said`.
- `ui.conf`: a title above the pages; page `main` with "Taps: {count}", "Web: {said}", and a
  "Tap me" button (`tap="event hello.tap"`).
- `www/index.html`: shows the tap count (polling `app msgs`) and sends a text field with `app msg`.

## 5. Evidence

Host: `cargo test --manifest-path oetd/Cargo.toml` passes 49 of 49. The new tests:
- `apps::tests::conf_rules`;
- `apps::tests::the_hello_app_checks` (exec bit kept);
- `apps::tests::messages_and_refusals`;
- `data::tests::save_sequence` (the `apps/` cap).

Board: RAM image `build/oet213h-1793023596-ram`, fresh boot. The image is 13,984,688 B, under the
16 MiB limit.

```text
$ tar -cf hello.tar hello ; tools/oet push hello.tar /tmp/hello.tar
app list                 {"ok":true,"apps":[]}
app install /tmp/hello.tar   {"ok":true}
app list                 {"ok":true,"apps":[{"name":"hello","version":"1","needs":["touch"],"web":"/apps/hello/","active":false}]}
  apps/hello: app.conf 0644, hello.sh 0755, ui.conf 0644, www/index.html 0644; mount back to ro
app start hello          {"ok":true}
  2200 2200 /bin/sh …/hello.sh   2211 2200 …/hello.sh   2212 2200 /bin/nc -U /run/oetd.sock   2213 2200 …
  app logs hello → ["hello started"]; ui page → "main"; ui vars → {"count":"0","said":"-"}
  ui get → "source":"app:hello"; app.active → hello
GET /apps/hello/   no auth: 401 · with the password: 200 (<title>Hello app</title>)
```

- **Web → app.** In a browser (Chromium, Playwright) on `/apps/hello/`, the text "Bonjour du web" was
  sent. The app logged `web said: Bonjour du web`, and `ui vars` → `"said":"Bonjour du web"`.
- **App → web.** The user tapped "Tap me" 11 times. The app logged `tap 1` … `tap 11`, `ui vars` →
  `"count":"11"`, `app msgs hello web 0` lists `{"taps":1}` … `{"taps":11}`, and the browser page
  showed **11**.
- **Crash.** `kill -9` of the group leader; the app restarted (`exited rc=-1`, `hello started`). This
  first test left the old group's children running. Fixed: the supervisor now signals the whole
  group after any exit.
- Image `build/oet213h-1793024180-ram`, fresh boot with `app.active` = hello:
  - the app **started at boot**: `OETD app {"active":"hello","pid":778}`, then
    `OETD ui {"source":"app:hello"…}`;
  - `kill -9 778` → only the new group (1629) is left; no orphans.
- **`app stop`.** No `hello.sh` process left; `ui get` → `"source":"/run/data/oetd/ui.conf","saved":true`;
  `app.active` removed; mount `ro`. The label rows of `/dev/fb1` hash to `7cd6c380…`, the saved
  platform screen ([oetd-ui.md](oetd-ui.md), step 4).

### 2026-10-28: app data and USB media (#7)

Build `5b4ecc6cc2dd` on the eMMC, fresh boot: `app data photobooth list` →
`{"ok":true,"dir":"/run/data/oetd/apps-data/photobooth","files":[]}`; `set usb mount` →
`/dev/sda1 on /run/usb/sda1 type vfat (rw,nosuid,nodev,noexec,noatime,…)`, `get usb` →
`{"devices":[{"block":"sda","size_bytes":30579621888,"mount":"/run/usb/sda1"}]}`; `set usb unmount` → no
`/run/usb` mount left; `mmcblk0p2` (rootfs) 0 writes. From `/run` the same day: `put settings.json` /
`list` / `get` / `delete` round trip, the file readable at `apps-data/hello/settings.json`, `get ../ui.conf`
refused by the name check, oet-data back to `ro`.
