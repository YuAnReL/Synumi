#!/usr/bin/env python3
"""Test Windows submit interception against a temporary local form, never Codex."""

import base64
import json
import os
import shutil
import subprocess
from pathlib import Path


def windows_path(path):
    if os.name == "nt":
        return str(path)
    return subprocess.check_output(["wslpath", "-w", str(path)], text=True).strip()


def main():
    executable = shutil.which("powershell.exe") or shutil.which("powershell")
    if not executable:
        print(json.dumps({"status": "windows_powershell_required"}))
        return 1
    source = Path(__file__).with_suffix(".cs").resolve()
    try:
        source_b64 = base64.b64encode(windows_path(source).encode("utf-8")).decode("ascii")
    except (OSError, subprocess.SubprocessError):
        print(json.dumps({"status": "windows_source_path_unavailable"}))
        return 1
    script = Path(__file__).with_suffix(".ps1").read_text(encoding="utf-8")
    command = (
        "$path = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('"
        + source_b64 + "'))\n& {\n" + script + "\n} -SourcePath $path"
    )
    encoded = base64.b64encode(command.encode("utf-16le")).decode("ascii")
    try:
        result = subprocess.run(
            [executable, "-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand", encoded],
            capture_output=True, timeout=20,
        )
    except subprocess.TimeoutExpired:
        print(json.dumps({"status": "timeout", "codex_submitted": False}))
        return 1
    try:
        report = json.loads(result.stdout.decode("utf-8-sig").strip())
    except (UnicodeError, json.JSONDecodeError):
        print(json.dumps({"status": "invalid_host_output", "codex_submitted": False}))
        return 1
    print(json.dumps(report, indent=2))
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
