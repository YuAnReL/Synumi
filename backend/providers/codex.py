"""Run an isolated text-editing request using the extension's Codex runtime."""

import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
from urllib.request import getproxies


from .errors import RefinementError


def model_environment():
    """Give native Windows model processes the user's static system proxy."""
    environment = os.environ.copy()
    # Explicit variables, including empty values, retain their existing meaning.
    # Desktop launches often have only registry proxy settings, which the model
    # runtime did not use in the reproduced native Windows request.
    proxy_keys = {"http_proxy", "https_proxy", "all_proxy", "no_proxy"}
    if platform.system() == "Windows" and not any(key.lower() in proxy_keys for key in environment):
        for protocol, address in getproxies().items():
            if protocol in ("http", "https") and address:
                environment[protocol.upper() + "_PROXY"] = address
    return environment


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
    raise RefinementError("The Codex runtime was not found. Configure codex_path locally.", reason="model_runtime_unavailable")


def configured_generator(settings):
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
            if "model_reasoning_effort" in settings:
                command.extend(["-c", "model_reasoning_effort=" + json.dumps(settings["model_reasoning_effort"])])
            command.append("-")
            try:
                result = subprocess.run(
                    command, input=json.dumps({"draft": draft}, ensure_ascii=False),
                    cwd=root, capture_output=True, text=True, encoding="utf-8",
                    env=model_environment(),
                    timeout=settings.get("timeout_seconds", 60),
                )
            except subprocess.TimeoutExpired as error:
                raise RefinementError("The refinement request timed out.", reason="model_timeout") from error
            except OSError as error:
                raise RefinementError("The refinement runtime could not start.", reason="model_runtime_unavailable") from error
            if result.returncode != 0 or not response_file.exists():
                raise RefinementError("The refinement model was unavailable or returned an error.")
            try:
                return json.loads(response_file.read_text(encoding="utf-8"))
            except (OSError, ValueError) as error:
                raise RefinementError("The model did not return the requested JSON response.", reason="invalid_model_output") from error

    return generate
