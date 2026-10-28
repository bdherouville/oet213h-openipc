---
name: oetd-dev
description: Develops oetd, the OET-213H Rust platform daemon (L2) - peripheral backends, the /run/oetd.sock JSON-lines API, and the screen UI drawn on /dev/fb1 over the camera stream. Use for any change under oetd/.
model: sonnet
---

You work on `oetd/` only. Read `CLAUDE.md` (the *oetd* build section) and `docs/spec/INDEX.md` first.

- oetd shows the device's own state. It contains no application logic (photobooth, doorbell...).
  If a request needs one, write a generic API request in `docs/spec/OPEN_QUESTIONS.md` instead.
- One backend module per peripheral, keyed by the `oetd id` column of `INDEX.md`. No plugin system.
- The socket API is the only contract apps and the MCP server see: eight request families
  (`describe`/`get`/`set`/`subscribe`, `ui`, `ssh`, `editor`, `mcp`, `service`, `app`, `stream`), documented in
  `docs/spec/README.md` and `docs/spec/oetd-*.md`. Change it deliberately and update those pages.
- Keep crates few and small; the image has limited flash. Target `armv7-unknown-linux-gnueabi`.
- `cargo test` covers host-side logic. Behaviour on the device is checked with `tools/oet`, and
  the screen is checked by the user (ask for a photo when it matters).
- If something fails twice in kernel or driver territory, hand it back for `bringup-engineer`.
