#!/usr/bin/env python3
"""Run the bounded Windows accessibility probe; never submit a prompt."""

import argparse
import base64
import json
import shutil
import subprocess
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("inspect", "round-trip"), default="inspect")
    parser.add_argument("--window-title-contains", default="word-refiner")
    parser.add_argument("--process-id", type=int, default=0)
    args = parser.parse_args()
    if args.process_id < 0 or not args.window_title_contains:
        parser.error("Use a nonnegative process ID and a nonempty window title filter.")
    executable = shutil.which("powershell.exe") or shutil.which("powershell")
    if not executable:
        parser.error("This probe requires Windows PowerShell on Windows or through WSL interop.")

    parameters = {
        "Mode": "RoundTrip" if args.mode == "round-trip" else "Inspect",
        "WindowTitleContains": args.window_title_contains,
        "TargetProcessId": args.process_id,
    }
    parameters_b64 = base64.b64encode(json.dumps(parameters).encode("utf-8")).decode("ascii")
    script = Path(__file__).with_suffix(".ps1").read_text(encoding="utf-8")
    command = (
        "$config = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('"
        + parameters_b64
        + "')) | ConvertFrom-Json\n"
        + "$arguments = @{}; $config.PSObject.Properties | ForEach-Object {"
        + "$arguments[$_.Name] = $_.Value }\n& {\n"
        + script
        + "\n} @arguments"
    )
    encoded = base64.b64encode(command.encode("utf-16le")).decode("ascii")
    try:
        result = subprocess.run(
            [executable, "-NoProfile", "-NonInteractive", "-EncodedCommand", encoded],
            capture_output=True,
            timeout=30,
        )
    except subprocess.TimeoutExpired:
        print(json.dumps({"status": "timeout", "restoration": "unverified", "submitted": False}))
        return 1
    try:
        report = json.loads(result.stdout.decode("utf-8-sig").strip())
    except (UnicodeError, json.JSONDecodeError):
        # Avoid printing unstructured host errors or script output containing user data.
        print(json.dumps({"status": "invalid_host_output", "submitted": False}))
        return 1
    print(json.dumps(report, indent=2, ensure_ascii=True))
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
