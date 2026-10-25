"""Select opt-in draft editing versus existing submit-time review."""

import json
from pathlib import Path


def interaction_mode(settings_file):
    path = Path(settings_file)
    if not path.exists():
        return "submit"
    settings = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(settings, dict):
        raise ValueError("Invalid settings.")
    mode = settings.get("interaction_mode", "submit")
    if mode not in ("submit", "shortcut"):
        raise ValueError("Invalid interaction_mode.")
    return mode
