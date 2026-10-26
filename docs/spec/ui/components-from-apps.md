# UI components used by the apps

Layer L2. Spec only, 2026-10-26. This is a read-only inventory of the **screen** parts of the two apps
in the sibling repositories. App logic (SIP, Home Assistant, capture, storage, sharing, printing) is
left out. Each entry gives its source, behaviour, inputs and outputs, and its **mapping** to
`oetd-ui 1`:
- **exact**: drawable today;
- **partial**: drawable with a compromise;
- **none**: needs the gap named.

Gap ids `G*` and existing ids `E*` are in [components-oetd.md](components-oetd.md).

Sources:
- `DB` = `../oet213h-doorbell/src/oet-doorbell-rs/`; `T` = `DB/src/bin/oet-doorbell-touch.rs`.
- `PB` = `../oet213h-photobooth/`; `M` = `PB/rust/oet-photobooth/src/main.rs`;
  `A` = `PB/rust/oet-photobooth/src/local_admin.rs`; `Dc` = `PB/rust/oet-photobooth/c/display.c`.

## Doorbell (`oet-doorbell-touch`)

One Rust process draws `/dev/fb1` by hand: no toolkit, no image files, French only. The screen is
driven only by app state. `from-openipc/` holds no UI code.

| Id | Component | Source | Behaviour, inputs/outputs | Mapping |
| --- | --- | --- | --- | --- |
| D1 | Two layouts chosen by state | `T`:1148, 1166-1207 (home), 1208-1290 (action); states `T`:1359-1411 | **home**: `standby`, `idle`, `call_failed`. **action**: `calling`, `connected`, `delivery_*`, `starting`, `recording`, `finalizing`, `ended`, `saved`, `record_failed`, `busy`, `unavailable`. Full redraw on a state change (`T`:1826-1872). `unavailable` when the status file is older than 3 s (`T`:45, 1445-1472) | none: G2 |
| D2 | Title / detail / action / hint text per state | `T`:1012-1099 (`copy_for`); `DB/src/lib.rs`:76-118 | French texts, e.g. "Appel en cours…", "Nous appelons la maison", "Message enregistré". Title colour sage 0x63c295 when connected | partial: E5 static only; G3 for state text, G6 for the fonts |
| D3 | SIP status line | `T`:1323-1331; `DB/src/lib.rs`:76-82 | SMALL, centred, y=16, 0x95a1b1: "SIP au démarrage : en attente / enregistré / non confirmé" | partial: E5 + G3 |
| D4 | Camera area with placeholder | `T`:1106-1138, 441-452, 362-440 | Rounded frame (157,102)-(443,598) r=16 with gradients. Video 480×270 rotated to 270×480 at (165,110), from a frame file (`OETPV001` header, polled every 33 ms, stale after 1 s). Placeholder: camera icon + "Caméra locale / indisponible" | partial: E2 at a fixed size; G8 size/position, G7 frame, G4 placeholder icon. The frame file is not UI (OPEN_QUESTIONS) |
| D5 | Ring button and pill buttons | `T`:773 (ring), 891-923 (bell), 924-1003, 1188-1207 (pills); action button `T`:1208-1290 | Disc r=64 with rings r=76/70, brass or coral gradient, bell icon, label. Pills (42,850)-(558,908) "Livraison de colis" and (42,920)-(558,978) "Laisser un message" with icons, greyed 0x66717f in `call_failed`. Action disc r=60: handset / stop / arrow by state | partial: E6 + E8 icons; none for discs and gradients (G7) or greyed (G5) |
| D6 | Fonts | `DB/src/bin/ui_font_atlas.rs`; `T`:629-666 | 4-bit alpha atlas, 125 code points (ASCII + French accents, œ Œ ’ …), 4 faces BODY/SMALL/TITLE/BUTTON, cap heights 14–29 px, "?" for anything else | none: G6 |
| D7 | Touch → app events | `T`:116-176, 1546-1676 | Single tap on **release**. Hit areas: Livraison, Message, Ring (`T`:1562-1608); action screens one big zone. Writes `ring`/`delivery`/`message`/`hangup`/`dismiss`/`stop_recording` to the FIFO `/run/oet-doorbell/events`. No visual or sound feedback | none: G1, G16 |
| D8 | App → screen state, startup handshake | `DB/src/main.rs`:375-411; `T`:67-85, 1488-1508 | `panel.status` key=value file (state, sip_registration, media_direction, call_reason, recording_start_pending, status_boottime_ms), heartbeat 1 s. Gate byte "G" on stdin; "R" on fd 3 after the first frame | none: G3 (variables replace the file), G17 |
| D9 | Backgrounds | `T`:1156-1165 | Home 0x14171c, other screens 0x0c0e11 | exact: E1 (per page with G2) |

Not on the device screen: settings, dimming, animation, sounds. The web panel (`DB/src/web-assets/`)
has a standby clock, an 18 s wake timeout and a pulse animation, but it is a browser page, not the
device screen.

## Photobooth (`oet-photobooth`, LVGL 9.5 through a C shim)

One process. `App::render()` rebuilds the whole screen on every change (`M`:1688). French by default,
English with a toggle.

| Id | Component | Source | Behaviour, inputs/outputs | Mapping |
| --- | --- | --- | --- | --- |
| P1 | About 12 screens and modals | `M`:1688-1938; `PB/rust/oet-session-core/src/guest.rs`:41-61, 171-220 | Attract, format picker, framing, filter/frame/layout pickers, review (photo/video/sheet/original), delivery (choices/QR/print/email), status, delete confirm, motion modal, caption modal, admin overlay | none: G2 (pages + modals) |
| P2 | Theme and buttons | `M`:742-791; `PB/rust/oet-photobooth/src/settings.rs`:14-16, 651-690 | 8-colour palette from settings. `action_button` radius 24, border 2. Pressed/checked = accent, focus border 4 px, disabled = muted. FR/EN checked toggles (`M`:2096-2116) | partial: E6; G13 palette, G5 checked/disabled, G7 border/focus |
| P3 | Labels | `M`:720-740, 1708 | x 32, width 536, centred; "PHOTOBOOTH" at y=48; event name / welcome text from settings | partial: E5; G3 for settings text, G6 for the fonts |
| P4 | Live framing view | `M`:2537-2589; `PB/from-openipc/oet-photobooth/package/oet-hwd/fb_native_preview.h`:122 | Video over the top 888 rows (x 50–550); bottom bar Retour / Filtres / Photo-Vidéo at y=888; countdown label at y=80 | partial: E2 at the wrong size; G8, G3 |
| P5 | Attract slideshow and logo | `M`:1952-2046 | JPEG ≤591×960 at (0,112), 6 s per image; logo ≤512×512 in a 160 px slot; title 32/48/64 px | none: G4 (run-time images, scaling, no JPEG decoder), G6 |
| P6 | Pickers | `M`:2191-2227 (format), 2421-2536 (layout/frame/filter) | Button grids, some with thumbnails ≤96 px of the current photo | partial: E6 + E8; G4 for thumbnails, G1 for choices |
| P7 | Review bar and buttons | `M`:2228-2420, 2603-2647 | Photo fitted in 536×720. Bottom bar at y=888 whose widths depend on which buttons exist; a row at y=798; buttons enabled by state | none: G4 (photo), G5 (presence/enabled), G1 |
| P8 | QR code | `M`:3016-3031; `PB/rust/oet-capture-runtime/src/share.rs`:126-127 | 440 px at (80,230), black on white, `http://<bind>/g/<token>`, expiry text | none: G10 |
| P9 | Timers on screen | `PB/rust/oet-session-core/src/guest.rs`:11-18, 232-243; `M`:6571-6606, 7283-7332 | Framing 60 s "N secondes". Review 45 s and delivery 30 s → home. "Accueil dans N s" for the final 10 s, with notice colours. "Plus de temps" restarts | partial: app-owned timers + G3 text + G2 page change |
| P10 | Video / GIF review, sheet grid | `M`:2721-2840; `Dc`:315-374 | Poster RGB565 600×1024 scaled to 421×720; animated GIF ×0.75; 2×2 grid of 260×310 thumbnails | none: G4, G12 (GIF) |
| P11 | Camera overlays | `PB/from-openipc/oet-photobooth/package/oet-preview/oet_countdown.h`:22-74; `fb_native_preview.h`:39-50, 240-250 | 3-2-1 ring countdown centred (300,460) r=108–120; white shutter flash 60 ms; progress bar y 812–852; recording red dot (50,60) + time bar; metering square | none: G9 |
| P12 | Fonts and drawing | `PB/rust/oet-photobooth/c/lv_conf.h`; `PB/rust/oet-photobooth/c/caption_font_32.c`; `Dc`:687-708 | Montserrat 24/32/48 + accented subset; double-buffered pan with VBL | none: G6, G14 |
| P13 | Email form | `M`:2842-2945 | Textarea (32,180,536,88) max 254, consent checkbox, live hint, LVGL keyboard (0,462,600,360), Envoyer enabled when valid | none: G11, G5 |
| P14 | Caption editor | `M`:2649-2719, 876-888; `Dc`:64-122 | Textarea 80 characters, AZERTY with 6 maps (lower, upper, symbols ×2, accented ×2), Latin-1 + Œœ Ÿ | none: G11, G6 |
| P15 | Languages | `M`:505-718 | FR/EN toggle (not saved), lookup table with patterns ("Vidéo N s", …) | app: texts through G3 (G15) |
| P16 | Touch | `M`:53-92, 290-462; `Dc`:741 | `LV_EVENT_CLICKED` (on release) only; no long press or swipe; touches during busy states discarded | none: G16 (release), G1 |
| P17 | Busy / status screens | `M`:1833-1920 | Title y=300 + detail y=370 ("Prise de vue en cours / Patientez"); Annuler only when cancellable; no spinner | partial: E5 + G3 + G5 |
| P18 | Delete confirmation and motion modal | `M`:1760-1813, 3546-3578 | Modal over the review / attract, two buttons, toggles | none: G2 (modal), G5 |
| P19 | Admin overlay | `A`:3018, 3777-3862, 4508+ | 6-digit PIN pad 3×3 (176×96); 14 pages of toggles, −/+ steppers, text fields; auto-exit after 180 s; talks to `local-admin.sock` | none: G2, G11, G5. Also a settings service question (app's own settings) |
| P20 | Screen → app events | `M`:62-92, 290-462 | About 40 click flags (SHUTTER, FILTER_CHOICE(n), LANGUAGE(n), …) read in `App::step` | none: G1 |
| P21 | Legacy prior art (not used by the Rust app) | `PB/from-openipc/oet-photobooth/package/oet-store/session_ui.h`:49-60, 463-497, 610-628; `PB/from-openipc/oet-photobooth/package/oet-store/UI.md` | Tap-to-meter AE point, dimmed live video behind the welcome screen (colour key), "Louez le vôtre" QR, gold spinner, UI design rules (24 px margins, 552×200 cards) | reference only: G9 (dimmed video), G10 |

Not in the photobooth UI: dimming, sleep or backlight control; UI sounds; RFID; LEDs (the legacy C UI
drove the white light and a status pulse).
