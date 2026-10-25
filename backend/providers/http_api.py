"""Bounded, isolated API requests for Responses, Chat Completions and Messages."""

import http.client
import ipaddress
import json
import os
import queue
import re
import threading
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request, build_opener

from .errors import RefinementError
from .openai_chatgpt import NoRedirect, completed_refinement, MAX_RESPONSE_BYTES


API_PROVIDERS = frozenset({"openai_api", "openrouter", "openai_compatible", "anthropic"})
BASE_URLS = {"openai_api": "https://api.openai.com/v1", "openrouter": "https://openrouter.ai/api/v1",
             "anthropic": "https://api.anthropic.com/v1"}
KEY_ENVIRONMENTS = {"openai_api": "OPENAI_API_KEY", "openrouter": "OPENROUTER_API_KEY",
                    "anthropic": "ANTHROPIC_API_KEY", "openai_compatible": "WORD_REFINER_API_KEY"}


def base_url(settings):
    value = settings.get("base_url", BASE_URLS.get(settings["provider"], ""))
    if not isinstance(value, str) or len(value) > 4096 or any(c.isspace() or ord(c) < 32 for c in value):
        raise ValueError("Invalid API base URL.")
    parsed = urlsplit(value)
    if not parsed.hostname or parsed.username is not None or parsed.password is not None or parsed.query or parsed.fragment:
        raise ValueError("Invalid API base URL.")
    loopback = parsed.hostname.lower() == "localhost"
    try:
        loopback = loopback or ipaddress.ip_address(parsed.hostname).is_loopback
    except ValueError:
        pass
    if parsed.scheme != "https" and not (parsed.scheme == "http" and loopback):
        raise ValueError("Use HTTPS, or HTTP on loopback for a local provider.")
    parsed.port  # Refuse malformed/out-of-range ports before any request.
    value = value.rstrip("/")
    if settings["provider"] in {"openai_api", "openrouter"} and value != BASE_URLS[settings["provider"]]:
        raise ValueError("Use the compatible provider for a custom endpoint.")
    if value.endswith(("/responses", "/chat/completions", "/messages")):
        raise ValueError("Configure the API base, not a completion endpoint.")
    return value


def validate_api_settings(settings):
    base_url(settings)
    for field in ("model", "api_key_env", "credential_id"):
        if field in settings and (not isinstance(settings[field], str) or not settings[field].strip()
                                  or len(settings[field]) > 256 or any(ord(c) < 32 for c in settings[field])):
            raise ValueError("Invalid API settings.")
    if not settings.get("model"):
        raise ValueError("Choose an API model.")
    if "api_key_env" in settings and not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", settings["api_key_env"]):
        raise ValueError("Invalid API key environment variable.")
    if settings.get("response_format", "prompt") not in {"prompt", "json_object", "json_schema"}:
        raise ValueError("Invalid output format.")
    maximum = settings.get("max_output_tokens", 16384)
    if type(maximum) is not int or not 256 <= maximum <= 65536:
        raise ValueError("Invalid output token limit.")


def api_key(settings, authorization):
    if authorization is not None:
        expected = {"provider": settings["provider"], "base_url": base_url(settings), "model": settings["model"],
                    "credential_id": settings.get("credential_id", "")}
        if not isinstance(authorization, dict) or set(authorization) != {*expected, "api_key"} or any(
                authorization[key] != value for key, value in expected.items()):
            raise RefinementError("The API authorization no longer matches.", reason="model_auth_required")
        key = authorization["api_key"]
    else:
        if settings.get("credential_id"):
            raise RefinementError("The selected saved key is unavailable.", reason="model_auth_required")
        key = os.environ.get(settings.get("api_key_env", KEY_ENVIRONMENTS[settings["provider"]]))
    if not isinstance(key, str) or not key or len(key) > 32768 or any(c.isspace() or ord(c) < 32 for c in key):
        raise RefinementError("Configure an API key for this provider.", reason="model_auth_required")
    return key


def request_json(endpoint, payload, headers, timeout):
    request = Request(endpoint, data=json.dumps(payload, ensure_ascii=False).encode("utf-8"), method="POST",
                      headers={"Content-Type": "application/json", "Accept": "application/json", **headers})
    try:
        with build_opener(NoRedirect()).open(request, timeout=timeout) as response:
            if response.headers.get_content_type() != "application/json":
                raise ValueError("Expected a JSON completion.")
            raw = response.read(MAX_RESPONSE_BYTES + 1)
            if len(raw) > MAX_RESPONSE_BYTES:
                raise ValueError("Response exceeds the limit.")
            return json.loads(raw.decode("utf-8"))
    except HTTPError as error:
        reason = {401: "model_auth_required", 403: "model_access_denied", 429: "model_rate_limited"}.get(
            error.code, "model_request_failed")
        error.close()
        raise RefinementError("The editing API request failed.", reason=reason) from None
    except (TimeoutError, URLError) as error:
        timed_out = isinstance(error, TimeoutError) or isinstance(getattr(error, "reason", None), TimeoutError)
        raise RefinementError("The editing API connection failed.",
                              reason="model_timeout" if timed_out else "model_request_failed") from None
    except (OSError, http.client.HTTPException):
        raise RefinementError("The editing API connection failed.") from None


def parse_completion(response, provider):
    if not isinstance(response, dict) or response.get("error"):
        raise ValueError("Invalid API completion.")
    if provider == "openai_api":
        return completed_refinement(response)
    if provider == "anthropic":
        content = response.get("content")
        if (response.get("type") != "message" or response.get("role") != "assistant"
                or response.get("stop_reason") != "end_turn" or response.get("stop_details")
                or not isinstance(content, list) or not content or any(
                    not isinstance(part, dict) or part.get("type") != "text" or not isinstance(part.get("text"), str)
                    for part in content)):
            raise ValueError("Incomplete or unexpected Messages response.")
        return json.loads("".join(part["text"] for part in content))
    choices = response.get("choices")
    if not isinstance(choices, list) or len(choices) != 1 or not isinstance(choices[0], dict):
        raise ValueError("Expected one completion.")
    choice = choices[0]
    message = choice.get("message")
    if (choice.get("finish_reason") != "stop" or choice.get("error") or not isinstance(message, dict)
            or message.get("role") != "assistant" or message.get("refusal") or message.get("tool_calls")
            or message.get("function_call") or not isinstance(message.get("content"), str)):
        raise ValueError("Incomplete or unexpected Chat completion.")
    return json.loads(message["content"])


def configured_generator(settings, *, authorization=None):
    validate_api_settings(settings)

    def generate(instructions, draft, schema):
        key = api_key(settings, authorization)
        provider = settings["provider"]
        payload = {"model": settings["model"], "stream": False}
        content = json.dumps({"draft": draft}, ensure_ascii=False)
        effort = settings.get("model_reasoning_effort")
        maximum = settings.get("max_output_tokens", 16384)
        headers = {"Authorization": "Bearer " + key}
        if provider == "openai_api":
            path = "/responses"
            payload.update(instructions=instructions, input=[{"role": "user", "content": content}], store=False,
                           max_output_tokens=maximum,
                           text={"format": {"type": "json_schema", "name": "word_refiner", "strict": True, "schema": schema}})
            if effort:
                payload["reasoning"] = {"effort": effort}
        elif provider == "anthropic":
            path = "/messages"
            headers = {"x-api-key": key, "anthropic-version": "2023-06-01"}
            payload.update(system=instructions, messages=[{"role": "user", "content": content}], max_tokens=maximum)
        else:
            path = "/chat/completions"
            payload.update(messages=[{"role": "system", "content": instructions}, {"role": "user", "content": content}],
                           max_tokens=maximum)
            output_format = settings.get("response_format", "prompt")
            if output_format != "prompt":
                payload["response_format"] = {"type": output_format}
                if output_format == "json_schema":
                    payload["response_format"]["json_schema"] = {"name": "word_refiner", "strict": True, "schema": schema}
            if effort and provider == "openrouter":
                payload["reasoning"] = {"enabled": False} if effort == "none" else {"effort": effort, "exclude": True}
            elif effort:
                payload["reasoning_effort"] = effort
        timeout = settings.get("timeout_seconds", 60)
        result = queue.Queue(maxsize=1)

        def run():
            try:
                response = request_json(base_url(settings) + path, payload, headers, timeout)
                result.put((parse_completion(response, provider), None))
            except Exception as error:
                result.put((None, error))

        worker = threading.Thread(target=run, daemon=True)
        worker.start()
        worker.join(timeout)
        if worker.is_alive():
            raise RefinementError("The editing API request timed out.", reason="model_timeout")
        value, error = result.get_nowait()
        if error:
            if isinstance(error, RefinementError):
                raise error
            raise RefinementError("The model returned an invalid refinement.", reason="invalid_model_output") from None
        return value

    return generate
