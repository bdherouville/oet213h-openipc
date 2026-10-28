#!/usr/bin/env python3
"""PreToolUse(Bash): ask the user before any command that may write the board's flash."""
import importlib.machinery
import importlib.util
import json
import re
import sys
from pathlib import Path


def ask(reason):
    print(json.dumps({"hookSpecificOutput": {
        "hookEventName": "PreToolUse", "permissionDecision": "ask", "permissionDecisionReason": reason}}))


try:
    path = str(Path(__file__).resolve().parents[2] / "tools" / "oet")
    spec = importlib.util.spec_from_file_location("oet", path, loader=importlib.machinery.SourceFileLoader("oet", path))
    oet = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(oet)
    cmd = json.load(sys.stdin).get("tool_input", {}).get("command", "")
    # Any mention of a flash device node asks too: tools/oet push/fetch name one as a plain argument.
    if oet.FLASH.search(cmd) or re.search(oet.DEV, cmd, re.I):
        ask("This command can write the OET-213H flash/eMMC/U-Boot env. Confirm explicitly.")
except Exception as e:  # fail closed: a non-zero exit is non-blocking, so a broken guard would let the write through
    ask(f"flash guard failed ({e!r}); confirm this command does not write the OET-213H flash")
