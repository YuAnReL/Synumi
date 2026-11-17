"""Locate the native Codex executable for the legacy app-server adapter."""

import json
import os
from pathlib import Path
import platform
import shutil


def configured_runtime(settings_file):
    try:
        settings = json.loads(Path(settings_file).read_text(encoding="utf-8"))
    except FileNotFoundError:
        settings = {}
    if not isinstance(settings, dict):
        raise ValueError("Invalid Codex adapter settings.")
    if "codex_path" in settings:
        executable = settings["codex_path"]
        if not isinstance(executable, str) or not Path(executable).is_file():
            raise ValueError("Configure a valid codex_path for the Codex adapter.")
        return executable
    if executable := shutil.which("codex"):
        return executable
    home = Path.home()
    machine = "aarch64" if platform.machine().lower() in ("aarch64", "arm64") else "x86_64"
    system = {"Linux": "linux", "Darwin": "macos", "Windows": "windows"}.get(platform.system())
    filename = "codex.exe" if os.name == "nt" else "codex"
    candidates = []
    for extensions in (home / ".vscode-server/extensions", home / ".vscode/extensions", home / ".vscode-insiders/extensions"):
        candidates.extend(extensions.glob(f"openai.chatgpt-*/bin/{system}-{machine}/{filename}"))
    if candidates:
        return str(max(candidates, key=lambda item: item.stat().st_mtime))
    raise FileNotFoundError("The native Codex executable was not found. Configure codex_path for the Codex adapter.")
