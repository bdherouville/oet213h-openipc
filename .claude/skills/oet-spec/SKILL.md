---
name: oet-spec
description: Use when writing or updating the OET-213H hardware specification in docs/spec/ (INDEX.md, peripherals/*.md, README.md, OPEN_QUESTIONS.md). Template, status values and the sourcing rule.
---

# Writing the OET-213H spec

The spec is what future app developers, and the MCP server, read instead of this repository's
history. It must be short, factual, and current.

## Rules

- **Every fact names its source:** `measured` (command output on the device), `datasheet`
  (with a link or document name), `vendor-firmware` (file plus offset or string), `dts`
  (file:line) or `inferred` (with the reasoning). An unsourced fact is deleted.
- **Measured beats everything.** When sources disagree, keep the measured value and note the
  disagreement in `OPEN_QUESTIONS.md`.
- Paste the actual command output into the *Evidence* section, trimmed to the relevant lines.
  A description of the output is not the output.
- No history or narrative ("first we tried..."). Failed attempts go to `OPEN_QUESTIONS.md`.
- Write `—` for an unknown value. Never leave a guess unmarked.

## Files

- `docs/spec/INDEX.md`: one row per peripheral. This is the only place that holds the status.
- `docs/spec/peripherals/<id>.md`: one page per peripheral, copied from `_TEMPLATE.md`. `<id>` is
  lowercase with hyphens (`rfid`, `speaker`, `usb-host`) and matches the oetd id.
- `docs/spec/README.md`: device-level facts (SoC, RAM, flash layout, boot chain, power, connectors).
- `docs/spec/OPEN_QUESTIONS.md`: unknowns, blocked bring-ups, and L3 needs written as generic L2 API requests.

## Status values

| Status | Meaning |
| --- | --- |
| `unknown` | suspected, not yet seen on the device |
| `detected` | the device shows it (bus address, IRQ, compatible), but there is no working driver path |
| `driver-missing` | detected, and the driver is known to be absent from the image |
| `working` | the smoke test passes on the device; oetd does not expose it yet |
| `enabled` | the whole definition of done holds (CLAUDE.md), including the oetd tile |
| `blocked` | 3 failed attempts, see `OPEN_QUESTIONS.md` |
