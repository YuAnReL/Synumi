"""Run an isolated text-editing request using the extension's Codex runtime."""

import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile


class RefinementError(Exception):
    """A model request failed; its raw logs must not leak into the chat hook."""


def find_codex():
    """Use a configured runtime or the one bundled with the installed extension."""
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
        return str(sorted(candidates, key=lambda item: item.stat().st_mtime, reverse=True)[0])
    raise RefinementError("The Codex runtime was not found. Configure codex_path locally.")


def load_settings(filename):
    settings = json.loads(Path(filename).read_text(encoding="utf-8")) if Path(filename).exists() else {}
    if not isinstance(settings, dict) or settings.get("provider", "codex") != "codex":
        raise RefinementError("Configure a supported Word Refiner model provider.")
    timeout = settings.get("timeout_seconds", 60)
    if type(timeout) is not int or not 1 <= timeout <= 120:
        raise RefinementError("Model timeout must be between 1 and 120 seconds.")
    if "model" in settings and (not isinstance(settings["model"], str) or not settings["model"].strip()):
        raise RefinementError("Configure a valid model name.")
    if "codex_path" in settings and (not isinstance(settings["codex_path"], str) or not Path(settings["codex_path"]).is_file()):
        raise RefinementError("Configure a valid codex_path.")
    return settings


def configured_generator(filename):
    settings = load_settings(filename)
    executable = settings.get("codex_path") or find_codex()

    def generate(instructions, draft, schema):
        # A new temporary directory keeps repository context out of this edit.
        # Ephemeral sessions avoid adding a refinement thread to conversation history.
        with tempfile.TemporaryDirectory(prefix="word-refiner-model-") as directory:
            root = Path(directory)
            schema_file = root / "response-schema.json"
            response_file = root / "response.json"
            schema_file.write_text(json.dumps(schema), encoding="utf-8")
            command = [
                executable, "exec", "--ignore-user-config", "--ephemeral",
                "--sandbox", "read-only", "--skip-git-repo-check",
                "--cd", str(root), "--color", "never",
                "--output-schema", str(schema_file), "--output-last-message", str(response_file),
                "-c", "developer_instructions=" + json.dumps(instructions),
                "-c", 'web_search="disabled"',
            ]
            for feature in ("hooks", "shell_tool", "unified_exec", "multi_agent", "apps", "plugins", "browser_use", "computer_use", "image_generation"):
                command.extend(["--disable", feature])
            if settings.get("model"):
                command.extend(["--model", settings["model"]])
            command.append("-")
            try:
                result = subprocess.run(
                    command, input=json.dumps({"draft": draft}, ensure_ascii=False),
                    cwd=root, capture_output=True, text=True, encoding="utf-8",
                    timeout=settings.get("timeout_seconds", 60),
                )
            except (OSError, subprocess.TimeoutExpired) as error:
                raise RefinementError("The refinement request could not complete.") from error
            if result.returncode != 0 or not response_file.exists():
                raise RefinementError("The refinement model was unavailable or returned an error.")
            try:
                return json.loads(response_file.read_text(encoding="utf-8"))
            except (OSError, ValueError) as error:
                raise RefinementError("The model did not return the requested JSON response.") from error

    return generate
