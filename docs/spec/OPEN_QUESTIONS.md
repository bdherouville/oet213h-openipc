# Open questions

Unknowns, blocked bring-ups (after 3 attempts), and application needs rephrased as generic L2 API
requests. Resolved items are deleted, and their answer moves into the spec.

Format:

```
## <peripheral or topic>: <one-line question>
- Symptom / need:
- Tried (max 3): 1. ... 2. ... 3. ...
- Raw output:
- Next idea / who can answer:
```

## board: which physical unit is the bench device?
- Symptom / need: `/dev/ttyUSB-doorbell` points at `ttyUSB0`, and the doorbell unit is <serial redacted>. Is
  the photobooth unit (<serial redacted>) the same hardware revision?
- Next idea / who can answer: the user.

## board: are RFID, lights, buttons and Wi-Fi present on the OET-213H?
- Symptom / need: they are listed as candidates in INDEX.md and none has been observed yet.
- Next idea / who can answer: the phase 2 inventory (`oet-bringup` skill) plus vendor firmware strings.
