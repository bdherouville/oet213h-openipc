#!/usr/bin/env python3
"""PreToolUse(Bash): ask the user before any command that may write the board's flash."""
import importlib.machinery
import json
import sys
from pathlib import Path

oet = importlib.machinery.SourceFileLoader(
    "oet", str(Path(__file__).resolve().parents[2] / "tools" / "oet")).load_module()

cmd = json.load(sys.stdin).get("tool_input", {}).get("command", "")
if oet.FLASH.search(cmd):
    print(json.dumps({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "ask",
        "permissionDecisionReason": "This command can write the OET-213H flash/eMMC/U-Boot env. Confirm explicitly.",
    }}))
