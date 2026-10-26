# oetd UI components: what exists and what is missing

Layer L2. Spec only, 2026-10-26. The format is `oetd-ui 1` ([../oetd-ui.md](../oetd-ui.md) §2).
The gaps come from [components-from-apps.md](components-from-apps.md). [INDEX.md](INDEX.md) gives each one a
home and a priority.

## Existing (implemented, board-tested in UI v1 steps 1–3)

| Id | Component | What it does | Source |
| --- | --- | --- | --- |
| E1 | `screen bg=` | background colour outside the video | `oetd/src/layout.rs` `parse` |
| E2 | `video x y` / `video none` | the 338×600 camera band (VPSS → TDE into `/dev/fb1`), fixed size | `layout.rs`, `oetd/csrc/video.c` |
| E3 | `tile id` | peripheral tile: title, published tile text, green "recent" highlight for 1.5 s | `oetd/src/ui.rs` |
| E4 | `value id field` | one scalar field of `get <id>` as text | `ui.rs` |
| E5 | `label text` | static text, 8×8 font scaled 1–4, Latin-1, wrap, align | `ui.rs`, `oetd/src/font.rs` |
| E6 | `button text tap` | rounded box, 150 ms highlight when tapped, runs `set <id> <value>` | `ui.rs`, `backend/display.rs` |
| E7 | `rect color` | filled rectangle | `ui.rs` |
| E8 | `image name` | `images/<name>.img` (ARGB1555, bit 15 = opaque), own size | `ui.rs`, `layout.rs::decode_image` |
| E9 | red notice line | a rejected layout file, 10 s at the bottom of the screen | `ui.rs::banner` |
| E10 | hit-testing | topmost tappable widget wins; a touch on a dark screen only wakes it | `layout.rs::hit` |
| E11 | `ui get/preview/reset/save/images/image/image-delete` | layout and asset management over `/run/oetd.sock` | `oetd/src/api.rs` |
| E12 | `set backlight off <s>` | dark screen, touch wakes it | `backend/backlight.rs` |
| E13 | `subscribe` | every state change (`OETD <id> {…}`, `OETD ui {…}`) streamed to clients | `api.rs`, `state.rs` |

## Missing (gaps found in the apps)

Each gap names the apps that need it ([components-from-apps.md](components-from-apps.md) ids `D*` for the doorbell,
`P*` for the photobooth). A proposed shape is given only to show that it fits `oetd-ui`. The real
spec comes when the gap is scheduled.

### G1 tap events to apps
- **Need:** a tap must reach the app, not a peripheral. Doorbell: FIFO lines `ring`, `delivery`,
  `message`, `hangup`, `dismiss`, `stop_recording` (D7). Photobooth: about 40 click flags (P20).
- **Today:** `tap` accepts only `set <id> <value>`.
- **Proposal:** `tap="event <name>"`. oetd publishes `OETD event {"name":"<name>","widget":N}` and
  `subscribe` clients receive it. No shell, as today.

### G2 pages and navigation
- **Need:** several screens, chosen by app state. Doorbell: a "home" and an "action" layout (D1).
  Photobooth: about 12 screens, plus modals over them (P1).
- **Proposal:**
  - `page <name>` blocks in one file, so widgets belong to the page above them;
  - `ui page <name>` (socket) and `tap="page <name>"` (local navigation);
  - modals as a page drawn over another (`page name over=<page>`).

### G3 text bound at run time
- **Need:** titles, details, countdowns ("N secondes", "Accueil dans N s") and status lines change
  with app state (D2, D3, P3, P9).
- **Today:** `value` only reads peripheral state.
- **Proposal:**
  - apps publish variables: `ui var <name> <text>`;
  - `label text="{name}"` and `button text="{name}"` substitute them;
  - a variable change redraws like a peripheral change.

### G4 images set at run time
- **Need:** a review photo, sheet thumbnails, a video poster, the event logo and an attract slideshow
  (P5, P6, P10); the doorbell camera placeholder icon (D4).
- **Today:** `.img` files are uploaded once and drawn at their own size.
- **Proposal:**
  - `image slot=<name>`, filled by `ui image` at run time; it redraws when the image changes;
  - optional `fit=contain` scaling inside `w h`.

  The device has no JPEG decoder: apps convert to `.img`, or a decoder is added (decision needed).

### G5 conditional visibility and enabled state
- **Need:** disabled, greyed buttons (D5: Livraison/Message during `call_failed`; P7: Envoyer until the
  address is valid). Buttons shown only if a mode is enabled (P2). Checked and toggle states (P2: the
  FR/EN checked state, the admin toggles).
- **Proposal:** `show="{var}"`, `enabled="{var}"`, `checked="{var}"` on any widget, with variables
  from G3.

### G6 better text
- **Need:**
  - Proportional, anti-aliased fonts at roughly 14–48 px: doorbell 4-bit atlas (Manrope / Space
    Grotesk, 4 faces); photobooth Montserrat 24/32/48 (D6, P12).
  - Characters outside Latin-1: `œ Œ Ÿ ’ …`.
- **Today:** 8×8 bitmap at ×1–4, Latin-1 only.
- **Proposal:** a `font=<name>` key with font files in `oetd/fonts/` (bitmap atlas, 4-bit alpha),
  plus a UTF-8 subset beyond Latin-1.

### G7 shapes and styling
- **Need:**
  - rounded rectangles with a radius and border width, vertical gradients, discs and rings (doorbell
    ring button, pills, camera frame, D5);
  - vector-style icons (bell, parcel, mic, handset, …, D5);
  - a focus border (P2).
- **Proposal:**
  - `rect radius= border= border_color= gradient=`;
  - `circle cx cy r color border`;
  - icons as `.img` assets (no vector engine).

### G8 video size and placement
- **Need:**
  - doorbell: 270×480 rotated preview at (165,110) inside a framed area (D4);
  - photobooth: live video over the top 888 rows, full width (P4).
- **Today:** a fixed 338×600 band.
- **Proposal:** `video x y w h` within the VPSS/TDE scaling limits, to be measured on the board (L1
  fact).

### G9 overlays drawn over the video
- **Need (P11):** a 3-2-1 countdown ring, a white shutter flash (60 ms), a recording red dot with a time
  bar, a processing progress bar, a metering square.
- **Today:** no widget may overlap the video, because `video.c` rewrites it 30 times a second.
- **Proposal:** an overlay list composited by the video path (TDE with alpha after each frame):
  `overlay` widgets with the same keys as `rect`, `label` and `image`, plus a `flash` request.

### G10 QR code
- **Need (P8):** 440 px, black on white with a quiet zone, from a URL the app gives.
- **Proposal:** `qr text="{var}" x y size`, encoded by oetd (a small QR encoder, no crate if possible).

### G11 text entry and keyboards
- **Need:**
  - photobooth email form: textarea + keyboard (P13);
  - caption editor: 80 characters, AZERTY with 6 maps and accents (P14);
  - admin text fields and a 6-digit PIN pad (P19).
- **Proposal:** build keyboards from `button tap="event key:<c>"` (G1) and show the typed text with a
  variable (G3). The app keeps the text. A native `textinput` widget only if latency on the board
  requires it.

### G12 animation and timing on the device
- **Need:** an animated GIF (P10), a "pulse" while calling (web only, not the device), countdown labels
  (G3 covers the text), and automatic returns after a timeout (P9).
- **Proposal:**
  - timeouts and countdowns stay in the app, which sets a page or variable;
  - GIF playback as a separate gap only if an app needs it on the device (app decision);
  - no blinking in the engine for now.

### G13 theme palette
- **Need (P2):** 8 named colours from settings (background, accent, text, muted, …), changed without
  editing every widget.
- **Proposal:** `color <name>=#rrggbb` lines; colour keys accept `@name`; `ui var`-style updates.

### G14 tear-free drawing
- **Need (P12):** the photobooth renders into the hidden page, then pans (FBIOPAN, double buffer).
- **Today:** oetd writes the visible page in place.
- **Proposal:** draw into page 2 and pan, if tearing shows on the board (measure first).

### G15 languages
- **Need (P15):** an FR/EN toggle with a lookup table.
- **Home:** the app (texts through G3 variables). No string tables in the engine.

### G16 touch semantics
- **Need:** both apps fire taps **on release** (D7, P16). Neither uses long press or swipe.
- **Today:** oetd taps on touch-down.
- **Proposal:** fire on release inside the same widget (the standard cancel-by-sliding-out
  behaviour).

### G17 startup handshake
- **Need (D8):** the app waits until the first frame is on screen.
- **Proposal:** the existing `OETD ready` plus a published `ui {"drawn":<gen>}` after the first draw
  of each layout.

## Not UI (go to `OPEN_QUESTIONS.md` as L2 requests)
- The camera frame for apps: the doorbell needs a 480×270 RGB1555 preview frame file (D4), and the
  photobooth needs capture and stills.
- Camera AE metering point from a touch (photobooth legacy tap-to-meter).
- Audio playback of a file (photobooth video replay audio).
