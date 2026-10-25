"""Configure editing models independently of the target coding assistant."""

import json
from pathlib import Path

from .errors import RefinementError
from .http_api import API_PROVIDERS, validate_api_settings


def load_settings(filename):
    try:
        settings = json.loads(Path(filename).read_text(encoding="utf-8")) if Path(filename).exists() else {}
    except (ValueError, OSError, UnicodeError) as error:
        raise RefinementError("Could not read the model settings.", reason="model_settings_invalid") from error
    if (not isinstance(settings, dict) or not isinstance(settings.get("provider", "codex"), str)
            or settings.get("provider", "codex") not in {"codex", "openai_chatgpt", *API_PROVIDERS}):
        raise RefinementError("Configure a supported Word Refiner model provider.", reason="model_settings_invalid")
    timeout = settings.get("timeout_seconds", 60)
    if type(timeout) is not int or not 1 <= timeout <= 120:
        raise RefinementError("Model timeout must be between 1 and 120 seconds.", reason="model_settings_invalid")
    if "model" in settings and (not isinstance(settings["model"], str) or not settings["model"].strip()):
        raise RefinementError("Configure a valid model name.", reason="model_settings_invalid")
    if "model_reasoning_effort" in settings and (
        not isinstance(settings["model_reasoning_effort"], str)
        or settings["model_reasoning_effort"] not in {"none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"}
    ):
        raise RefinementError("Configure a valid model reasoning effort.", reason="model_settings_invalid")
    if settings.get("provider", "codex") == "codex" and "codex_path" in settings and (
        not isinstance(settings["codex_path"], str) or not Path(settings["codex_path"]).is_file()
    ):
        raise RefinementError("Configure a valid codex_path.", reason="model_settings_invalid")
    if settings.get("provider") in API_PROVIDERS:
        try:
            validate_api_settings(settings)
        except (ValueError, TypeError):
            raise RefinementError("Configure valid API settings.", reason="model_settings_invalid") from None
    return settings



def configured_generator(filename, *, authorization=None):
    settings = load_settings(filename)
    if settings.get("provider") == "openai_chatgpt":
        from .openai_chatgpt import configured_generator as chatgpt_generator
        return chatgpt_generator(settings, authorization=authorization)
    if settings.get("provider") in API_PROVIDERS:
        from .http_api import configured_generator as api_generator
        return api_generator(settings, authorization=authorization)
    from .codex import configured_generator as codex_generator
    return codex_generator(settings)
