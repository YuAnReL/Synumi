"""Save exact prompt text locally when Word Refiner debug mode is enabled."""

import json
import os
from pathlib import Path
import tempfile


SETTINGS_FILE = Path(__file__).resolve().parents[1] / "word-refiner-settings.json"
FILENAMES = {
    "original": "original-prompt.txt",
    "approved": "approved-prompt.txt",
    "submitted": "codex-prompt.txt",
}


def save_debug_prompt(database, stage, prompt, settings_file=None):
    """Debug output must never change a review decision or break submission."""
    temporary = None
    try:
        settings = json.loads(Path(settings_file or SETTINGS_FILE).read_text(encoding="utf-8"))
        if not isinstance(settings, dict) or settings.get("debug") is not True:
            return False
        directory = Path(database).parent / "debug"
        directory.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=directory, prefix=".prompt-", delete=False) as stream:
            temporary = Path(stream.name)
            stream.write(prompt.encode("utf-8"))
        os.replace(temporary, directory / FILENAMES[stage])
        return True
    except (OSError, ValueError, TypeError):
        return False
    finally:
        if temporary is not None:
            try:
                temporary.unlink(missing_ok=True)
            except OSError:
                pass
