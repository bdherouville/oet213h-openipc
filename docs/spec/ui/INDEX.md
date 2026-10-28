# UI spec index

Layer L2, 2026-10-26. Every spec needed for a complete device UI, with where it belongs.
- [components-from-apps.md](components-from-apps.md): what the doorbell (`D*`) and photobooth (`P*`)
  screens use.
- [components-oetd.md](components-oetd.md): oetd's existing components (`E*`) and the gaps (`G*`).

**Home** is where the work belongs:
- **engine**: the oetd layout format and renderer;
- **socket**: a `/run/oetd.sock` request;
- **service**: a separate process (httpd editor, settings, future MCP server);
- **app**: out of scope here, lives in the app repository.

**Status:**
- **exists**: implemented and board-tested;
- **spec**: written down, not implemented;
- **to write**: named here, spec still to write.

**Priority:**
- **v1**: needed for "UI v1 done", the scope of [../oetd-ui.md](../oetd-ui.md);
- **v2-P1**: blocks any app from moving onto oetd;
- **v2-P2**: needed for a faithful port of an app;
- **v2-P3**: one app or one screen only.

## Existing

| Spec | Home | Status | Needed by | Priority |
| --- | --- | --- | --- | --- |
| E1–E10 layout widgets, notice line, hit-testing | engine | exists | both | v1 |
| E11 `ui …` requests (preview, save, images) | socket | exists | both, editor | v1 |
| E12 backlight off/wake | socket | exists | doorbell (standby, web only today) | v1 |
| E13 `subscribe` | socket | exists | both | v1 |
| oet-data write path, `.prev`, 8 MiB cap | engine | exists ([../oetd-ui.md](../oetd-ui.md) §1) | all settings | v1 |
| SSH on/off (off by default), public keys | service (dropbear, started by oetd) + socket | exists ([../oetd-settings.md](../oetd-settings.md)) | maintenance | v1 |
| SSH key field and on/off switch in the HTTP console | service (editor CGI) | exists ([../oetd-settings.md](../oetd-settings.md)) | maintenance | v1 |

## Remaining for v1

| Spec | Home | Status | Needed by | Priority |
| --- | --- | --- | --- | --- |
| Web editor: httpd, CGI, `index.html`, `editor password/off` | service | exists ([../oetd-ui.md](../oetd-ui.md) §5) | users, apps' designers | v1 |
| Editor/engine pixel agreement | service + engine | exists (the editor shows `ui render`) | editor | v1 |

## Gaps (v2)

| Spec | Home | Status | Needed by | Priority |
| --- | --- | --- | --- | --- |
| G1 tap events to apps (`tap="event <name>"`) | engine + socket | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | doorbell D7, photobooth P20 | v2-P1 |
| G2 pages, navigation, modals | engine + socket | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | D1, P1, P18, P19 | v2-P1 |
| G3 run-time text variables (`ui var`, `{name}`) | engine + socket | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | D2, D3, D8, P3, P9, P17 | v2-P1 |
| G5 visibility, enabled, checked bound to variables | engine | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | D5, P2, P7, P13, P18 | v2-P1 |
| G16 tap on release | engine | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | D7, P16 | v2-P1 |
| G17 "first frame drawn" signal | engine + socket | exists ([../oetd-ui.md](../oetd-ui.md) §2, pages/events) | D8 | v2-P1 |
| G4 run-time images (slot, fit) + JPEG decision | engine + socket | done: `ui image-ram`, image slots `w h` (#5); JPEG = `stream jpeg` (#4); `fit` open | D4, P5, P6, P7, P10 | v2-P2 |
| G6 proportional anti-aliased fonts, UTF-8 subset beyond Latin-1 | engine | partly: `size` up to 8 (#8); smooth font open, top ask from the photobooth (2026-10-28) | D6, P12, P14 | v2-P2 |
| G7 rounded rects with border, gradients, circles | engine | to write | D4, D5, P2 | v2-P2 |
| G8 video size and placement | engine (+ L1 VPSS/TDE limits) | done: `video x y w h`, per page (#6) | D4, P4 | v2-P2 |
| G13 theme palette (`color name=`, `@name`) | engine | to write | P2 | v2-P2 |
| G9 overlays over the video (countdown ring, flash, red dot, progress) | engine (video path) | done: any widget over the band is an overlay (#6) | P11 | v2-P3 |
| G10 QR code widget | engine | to write | P8, P21 | v2-P3 |
| G11 keyboards and text entry (from G1 + G3) | engine (+ app keeps the text) | to write | P13, P14, P19 | v2-P3 |
| G12 GIF playback | engine | to write if an app asks | P10 | v2-P3 |
| G14 tear-free drawing (page flip) | engine | to write after a board measurement | P12 | v2-P3 |

## Separate services

| Spec | Home | Status | Needed by | Priority |
| --- | --- | --- | --- | --- |
| Device settings directory (one file per topic) | service (oetd) | spec ([../oetd-settings.md](../oetd-settings.md)) | all | v1 |
| Apps: install, supervision, screen ownership, web app, `app msg` | engine + socket + service (httpd) | exists ([../oetd-apps.md](../oetd-apps.md)) | both apps | v2-P1 |
| App settings (event name, theme, timeouts) stored by oetd for an app | socket + settings | to write | P2, P3, P19 | v2-P2 |
| Camera streaming to several clients (editor, apps, Home Assistant) with **go2rtc** | service (oetd `stream h264` + go2rtc as a `service`) | platform done and verified, 2026-10-26 ([../oetd-services.md](../oetd-services.md)): two RTSP viewers at once through go2rtc. To write: the editor's player in place of the `ui video` 1 fps still | editor, D4, P4 | v2-P2 |
| MCP server over the socket API | service | **done** (2026-10-26) | agents | [oetd-mcp.md](../oetd-mcp.md) |

## App-owned (out of scope)

| Spec | Home | Needed by |
| --- | --- | --- |
| Timers and timeouts (framing 60 s, review 45 s, …) | app (drives G2 pages and G3 text) | P9, D1 |
| Translations (FR/EN tables) | app (G15: texts through G3) | P15 |
| Call, capture, sharing, printing logic | app | both |

## Not UI (L2 requests in `../OPEN_QUESTIONS.md`)

- A camera frame or still for apps (doorbell preview frame D4, photobooth capture).
- Camera AE metering point from a touch (P21).
