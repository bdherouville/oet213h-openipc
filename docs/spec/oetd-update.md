# oetd updates: apps and the OS from a file or from GitHub releases

Layer L2. Status: **spec + implemented** 2026-10-29 (#13, #14). Code: `oetd/src/update.rs`, `oetd/www/upload.cgi`,
the Updates section of the editor (`oetd/www/index.html`).

An operator updates a unit without a serial console or ssh, in three ways:

- **Upload from a laptop** (#13): the editor (admin password) sends the file to the unit.
- **USB stick** (#13): the editor lists the app and OS tars at the top of a stick.
- **GitHub releases** (#14): the unit downloads the latest (or a pinned) release of the app repo and of the OS
  repo, private repos read with a token. A button, or daily on its own.

Every path checks the file before anything is written. An app goes through `app install`
([oetd-apps.md](oetd-apps.md) §2: data kept, previous version kept for `app rollback`, the running app restarted).
The OS goes through OpenIPC's `sysupgrade` ([oetd-flash.md](oetd-flash.md)), which keeps oet-data (apps, their
data, settings).

## 1. Files

| What | Format |
| --- | --- |
| App | the app's `.tar` (`tools/package.sh` in the app repo), as for `app install` |
| OS | `oet213h-os.tar`: a plain tar of `uImage.hi3516cv500` and `rootfs.squashfs.hi3516cv500`. `make` writes it to `build/oet213h-<t>-ram/images/` (`build_ram_admission.py os_tar`, same images = same bytes) |

Publishing a release (from the host):

```sh
gh release create <tag> build/oet213h-<t>-ram/images/oet213h-os.tar -R bdherouville/oet213h-openipc
gh release create <tag> photobooth.tar -R bdherouville/oet213h-photobooth
```

GitHub gives every release asset a sha256 (`"digest":"sha256:…"` in the release JSON); the unit refuses an asset
without one, and a download whose sha256 differs.

## 2. Settings: `oet-data/oetd/update.conf` (0600)

`key=value` lines, written with `update set <key> <value>` (an empty value removes the key). They are on oet-data,
so they survive app and OS updates.

| Key | Value |
| --- | --- |
| `app_repo` | `owner/name` of the app's repo; its release's first `*.tar` asset is the app |
| `os_repo` | `owner/name` of the OS repo; its release's `oet213h-os.tar` asset is the OS |
| `token` | a GitHub fine-grained token, read-only (Contents: read) on both repos. Empty: public repos. Never shown back: `update get` gives `…` and its last 4 characters |
| `tag` | a release tag to pin every unit to; empty or `latest` = the latest release |
| `auto` | `off`, or an hour 0–23 (UTC): check at boot and daily at that hour, and install the app release when it is not the one installed |
| `auto_os` | `1`: the automatic check installs the OS release too. Default: OS updates stay manual |

`oet-data/oetd/update.state` keeps the sha256 of the app and OS assets installed last (`app=…`, `os=…`): that is
how the unit knows a release is already installed. An app installed by hand (upload, USB, path) is not one of them.

## 3. Requests (socket, editor CGI)

| Request | Reply / effect |
| --- | --- |
| `update get` | `{"ok":true,"value":{"app_repo","os_repo","token","tag","auto","auto_os","os":<GITHUB_VERSION>,"latest":{"app":{"tag","asset","sha256","installed"}\|null,"os":…},"checked":<unix time>\|null,"busy","running","result","error"}}` |
| `update set <key> <value>` | §2; the value is checked before the write |
| `update check` | reads the release of each repo set now (HTTPS, 15 s connect timeout) |
| `update app` | the app release: download to `/tmp` (32 MiB at most), sha256, `app install`, `update.state` |
| `update os` | the OS release: download (48 MiB at most), sha256, then as `os-file` |
| `update os-file <path>` | the OS from a tar on the device (§4) |
| `update busy 1\|0` | an app says a guest is using it: no update starts while it is 1 |
| `update usb` | `set usb mount`, then `{"ok":true,"files":[{"path","kind":"app"\|"os","bytes"}]}` for the tars at the top of the stick |

The state is also published: `OETD update {…}` (the `value` above). MCP tools: `update_get`, `update_check`,
`update_app`, `app_rollback` (an OS update is not an MCP tool: it is a flash write and a reboot).

One update runs at a time (`"running":true`, a second one is refused). A refusal (busy app, failed download,
sha256 mismatch, no asset) writes nothing and leaves `result` / `error` for `update get`.

## 4. OS update

1. The tar is unpacked to `/tmp/oetd-os/` (RAM), only its two images; an uploaded tar is deleted then. A tar
   without both is refused with nothing stopped.
2. The app is stopped without forgetting it (it starts again after the reboot), then the PCM/H.264 streams and the
   camera: MPP must be idle before the reboot (a reboot with VI running can panic the kernel).
3. `sysupgrade -z --kernel=/tmp/oetd-os/uImage.hi3516cv500 --rootfs=/tmp/oetd-os/rootfs.squashfs.hi3516cv500`,
   its output in `/tmp/oetd-sysupgrade.log`. It writes the kernel and rootfs MTDs (never U-Boot) and reboots;
   oet-data is not touched.
4. If sysupgrade ends without a reboot (it refused before writing), `update get` shows its rc and the end of
   its log, and the camera and the app come back.

## 5. HTTPS

oetd uses `ureq` 3 with rustls and ring, and the Mozilla roots built in (`webpki-roots`), the only crates in
oetd (about 1 MB of the binary). The board's BusyBox `wget` has no TLS and there is no curl. Redirects drop the
`Authorization` header (ureq's default), so the signed download URL GitHub redirects to never sees the token.
The certificate check needs the clock: the RTC sets it at boot.

## 6. Editor

The Updates section: installed OS version, latest releases and whether they are installed, the last result or
error; Check, Update app, Update OS (asks for confirmation), From USB stick (a list with Install buttons), an OS
file upload (confirmation); the settings of §2 in a fold. The Apps section has a file upload next to the path, and
Rollback on an app that has a previous version.

## Evidence

### 2026-10-29: build `ae167a2a53b2`, on the eMMC

oetd grows from 1.42 MB to 2.21 MB (ureq, rustls, ring). The upload CGI run as httpd runs it on the board
(`REQUEST_METHOD=POST QUERY_STRING=… CONTENT_LENGTH=… sh /run/oetd/www/cgi-bin/upload < file`):

```
upload?app hello v1, then v2      {"ok":true} {"ok":true}  → "version":"2",…,"prev":true
app rollback hello                {"ok":true}              → "version":"1",…,"prev":true
upload?app /etc/os-release        {"ok":false,"error":"/tmp/oetd-upload-1255.tar: cannot unpack (a directory or a .tar)"}
upload?os /etc/os-release         {"ok":false,"error":"…: not an OS archive (a tar with uImage.hi3516cv500 and rootfs.squashfs.hi3516cv500)"}
upload?bogus                      {"ok":false,"error":"upload?app or upload?os"}
ls /tmp/oetd-upload*              (none left)
hello running, upload v2          "version":"2",…,"active":true, new hello.sh pids
update check (AlexxIT/go2rtc, no token)   {"ok":false,"error":"AlexxIT/go2rtc v1.9.15: no matching asset"}
update check (token badtoken123)          {"ok":false,"error":"https://api.github.com/repos/AlexxIT/go2rtc/releases/latest: HTTP 401 Bad credentials"}
update get (token set)                    "token":"…n123"
update busy 1; update app                 {"ok":false,"error":"the app is busy (a guest is using it): try again later"}
```

OS upload: `upload?os` with the build's `oet213h-os.tar` (11 294 720 bytes) → `{"ok":true,"result":"installing the OS:
the device reboots"}`; the camera stopped, sysupgrade wrote and rebooted, `OETD ready`. After the reboot the eMMC
held the tar's images (kernel `46418beedd04659b…`, rootfs `31f3e536a062af45…`, sha256 of `mtdblock0/1` to the image
sizes), the camera streamed and the photobooth was running again. A download from a private release (`update app`,
`update os` with a token) was not run: it needs a release and a token from the repo owner.

### 2026-10-29: `http` for apps (#15), build `d2b9cdd39e6c`

```
http get https://api.github.com/zen -                    {"ok":true,"status":200,"body":"Accessible for all."}
http post http://httpbin.org/post /tmp/t15.bin           {"ok":false,"error":"https:// only"}
http post https://expired.badssl.com/ /tmp/t15.bin       {"ok":false,"error":"…: invalid peer certificate: certificate expired: …"}
http post https://httpbin.org/post /tmp/t15.bin Content-Type: application/octet-stream\nX-Test: oetd
                                                         {"ok":true,"status":200,…  echo: "Content-Length": "200000", "Content-Type": "application/octet-stream", "X-Test": "oetd"
http put https://httpbin.org/put /tmp/t15.bin            {"ok":true,"status":200,…  echo: "Content-Length": "200000"
```

(`/tmp/t15.bin`: 200 000 random bytes.)

### 2026-10-29: end to end from the private repos, build `00223005fb78`

Releases `app-e38829a8` (bdherouville/oet213h-photobooth, `photobooth.tar`) and `os-00223005fb78`
(bdherouville/oet213h-openipc, `oet213h-os.tar`); the user's fine-grained read-only token entered in the editor.

```
update check   "latest":{"app":{"tag":"app-e38829a8","asset":"photobooth.tar","sha256":"ea2688c2…","installed":true},
                         "os":{"tag":"os-00223005fb78","asset":"oet213h-os.tar","sha256":"ab5e7383…","installed":false}}
update app     {"ok":true,"result":"installed photobooth.tar app-e38829a8",…}   2.27 s; oet-booth pid 858 → 8486,
               apps-data/photobooth/{settings.json,stats.jsonl} kept, /tmp/oetd-download.tar gone
update os      {"ok":true,"result":"installing OS os-00223005fb78: the device reboots",…}
               → Starting kernel … OET_MEDIA ok, OETD ready; GITHUB_VERSION="00223005fb78848eaf46", camera streaming,
               photobooth active; mtdblock1 sha256 = the release's rootfs (bd1d1a46…)
update.state   app=ea2688c2…  os=ab5e7383…
```

The latest-release status is kept in RAM: after a reboot `update get` shows `"latest":{"app":null,"os":null}` until
the next check.
