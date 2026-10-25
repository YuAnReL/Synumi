"""Refine an explicitly supplied draft; never submit it or persist a conversation."""

import argparse
import json
import sys
from pathlib import Path

from backend.providers import configured_generator, load_settings, RefinementError
from backend.refinement.core import refine_text
from backend.providers.http_api import API_PROVIDERS, base_url


MAX_DRAFT_BYTES = 128 * 1024
FAILURE_REASONS = frozenset({"model_settings_missing", "model_settings_invalid", "model_runtime_unavailable",
                             "model_request_failed", "model_timeout", "invalid_model_output",
                             "model_auth_required", "model_access_denied", "model_rate_limited"})


def safe_reason(error):
    reason = getattr(error, "reason", None)
    return reason if isinstance(reason, str) and reason in FAILURE_REASONS else "model_request_failed"


def check_backend(settings_file):
    """Check local prerequisites without reading a draft or invoking the model."""
    if not Path(settings_file).is_file():
        return {"status": "error", "reason": "model_settings_missing"}
    try:
        settings = load_settings(settings_file)
        configured_generator(settings_file)
    except RefinementError as error:
        return {"status": "error", "reason": safe_reason(error)}
    except (ValueError, OSError, UnicodeError):
        return {"status": "error", "reason": "model_settings_invalid"}
    if settings.get("provider") == "openai_chatgpt":
        return {"status": "ready", "provider": "openai_chatgpt", "model": settings.get("model", "gpt-6-luna")}
    if settings.get("provider") in API_PROVIDERS:
        return {"status": "ready", "provider": settings["provider"], "model": settings["model"],
                "base_url": base_url(settings), "credential_id": settings.get("credential_id", "")}
    return {"status": "ready"}


def prepare_draft(text, settings_file, *, generator=None, authorization=None, options=None):
    if not isinstance(text, str) or not text.strip() or len(text.encode("utf-8")) > MAX_DRAFT_BYTES:
        raise ValueError("Provide a nonempty draft of at most 128 KiB.")
    try:
        if generator is None:
            generator = configured_generator(settings_file, authorization=authorization)
        result = refine_text(text, generator, options=options)
        if len(result.refined_text.encode("utf-8")) > MAX_DRAFT_BYTES:
            raise ValueError("The refinement is too large.")
        return {"status": "success", "original_text": text, "refined_text": result.refined_text}
    except (RefinementError, ValueError, OSError) as error:
        return {"status": "error", "original_text": text,
                "reason": "invalid_model_output" if isinstance(error, ValueError) else safe_reason(error),
                "error": "Refinement is unavailable. Your draft is unchanged. Check the model settings and try again."}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--settings", required=True, type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="Check local backend setup without a model request.")
    mode.add_argument("--settings-action", choices=("get", "validate", "save"),
                        help="Read or edit non-secret model settings without a model request.")
    args = parser.parse_args(argv)
    if args.check:
        print(json.dumps(check_backend(args.settings)))
        return 0
    if args.settings_action:
        from backend.api.model_settings import MAX_BYTES, settings_action
        try:
            payload = json.loads(sys.stdin.buffer.read(MAX_BYTES + 1).decode("utf-8"))
            print(json.dumps(settings_action(args.settings, args.settings_action, payload)))
            return 0
        except (ValueError, OSError, UnicodeError, RefinementError):
            print(json.dumps({"status": "error", "reason": "model_settings_invalid"}))
            return 1
    try:
        raw = sys.stdin.buffer.read(MAX_DRAFT_BYTES * 6 + 65536)
        payload = json.loads(raw.decode("utf-8"))
        if not isinstance(payload, dict) or "text" not in payload or set(payload) - {"text", "authorization", "refinement"}:
            raise ValueError("Invalid request.")
        authorization = payload.get("authorization")
        if authorization is not None and (not isinstance(authorization, dict) or set(authorization) not in (
                {"access_token"}, {"api_key", "provider", "model", "base_url", "credential_id"})):
            raise ValueError("Invalid authorization.")
        response = {"refinement": prepare_draft(payload["text"], args.settings, authorization=authorization,
                                               options=payload.get("refinement"))}
    except (ValueError, OSError, UnicodeError):
        print(json.dumps({"error": "invalid_draft_request"}))
        return 1
    print(json.dumps(response, ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
