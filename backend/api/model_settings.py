"""Read or atomically edit non-secret model settings over private worker I/O."""

import hashlib
import json
import os
from pathlib import Path
import uuid

from backend.providers import load_settings


FIELDS = frozenset({"provider", "model", "model_reasoning_effort", "timeout_seconds", "base_url",
                    "api_key_env", "credential_id", "response_format", "max_output_tokens"})
MAX_BYTES = 65536


def settings_action(filename, action, payload):
    filename = Path(filename)
    with filename.open("rb") as stream:
        original = stream.read(MAX_BYTES + 1)
    if len(original) > MAX_BYTES:
        raise ValueError("Settings exceed the limit.")
    settings = load_settings(filename)
    revision = hashlib.sha256(original).hexdigest()
    if action == "get":
        if payload != {}:
            raise ValueError("Invalid settings request.")
        return {"status": "ok", "revision": revision,
                "settings": {"provider": settings.get("provider", "codex"),
                             **{key: value for key, value in settings.items() if key in FIELDS}}}
    if (action not in {"validate", "save"} or not isinstance(payload, dict)
            or set(payload) != {"revision", "settings"} or payload["revision"] != revision
            or not isinstance(payload["settings"], dict) or set(payload["settings"]) - FIELDS):
        raise ValueError("Settings changed or request is invalid.")
    updated = {key: value for key, value in settings.items() if key not in FIELDS}
    updated.update(payload["settings"])
    if updated.get("provider") != "codex":
        updated.pop("codex_path", None)
    temporary = filename.with_name(filename.name + "." + uuid.uuid4().hex + ".tmp")
    try:
        encoded = (json.dumps(updated, ensure_ascii=True, indent=2) + "\n").encode("utf-8")
        if len(encoded) > MAX_BYTES:
            raise ValueError("Settings exceed the limit.")
        with temporary.open("xb") as stream:
            os.chmod(temporary, 0o600)
            stream.write(encoded)
        load_settings(temporary)
        if action == "validate":
            return {"status": "ok"}
        if filename.read_bytes() != original:
            raise ValueError("Settings changed.")
        backup = filename.with_name(filename.name + ".before-model-settings." + uuid.uuid4().hex + ".json")
        with backup.open("xb") as stream:
            os.chmod(backup, 0o600)
            stream.write(original)
        if filename.read_bytes() != original:
            raise ValueError("Settings changed.")
        os.replace(temporary, filename)
        return settings_action(filename, "get", {})
    finally:
        temporary.unlink(missing_ok=True)
