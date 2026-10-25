"""Call the public Responses API using an explicitly authorized ChatGPT plan."""

import http.client
import json
import queue
import threading
from urllib.error import HTTPError, URLError
from urllib.request import HTTPRedirectHandler, Request, build_opener

from .errors import RefinementError


ENDPOINT = "https://api.openai.com/v1/responses"
MAX_RESPONSE_BYTES = 2 * 1024 * 1024


class NoRedirect(HTTPRedirectHandler):
    # A bearer credential must never follow a redirect to a different endpoint.
    def redirect_request(self, *_args, **_kwargs):
        return None


def completed_refinement(response):
    if not isinstance(response, dict) or response.get("status") != "completed" or response.get("error"):
        raise ValueError("Incomplete response.")
    output = response.get("output")
    if not isinstance(output, list):
        raise ValueError("Invalid output.")
    messages = []
    for item in output:
        if not isinstance(item, dict):
            raise ValueError("Invalid output item.")
        if item.get("type") == "reasoning":
            continue
        if item.get("type") != "message" or item.get("role") != "assistant" or item.get("status") != "completed":
            raise ValueError("Unexpected output item.")
        content = item.get("content")
        if not isinstance(content, list) or not content or any(
            not isinstance(part, dict) or part.get("type") != "output_text" or not isinstance(part.get("text"), str)
            for part in content
        ):
            raise ValueError("Invalid or refused output.")
        messages.append("".join(part["text"] for part in content))
    if len(messages) != 1:
        raise ValueError("Expected one assistant response.")
    return json.loads(messages[0])


class StreamOutput:
    """Bind completed items to one response; deltas are never suggestions."""

    def __init__(self):
        self.response_id = None
        self.added = {}
        self.done = {}

    def observe(self, event):
        kind = event.get("type")
        if kind in {"response.created", "response.in_progress"}:
            response = event.get("response")
            response_id = response.get("id") if isinstance(response, dict) else None
            if not isinstance(response_id, str) or not response_id or (
                self.response_id is not None and response_id != self.response_id
            ):
                raise ValueError("Invalid response identity.")
            self.response_id = response_id
        elif kind in {"response.output_item.added", "response.output_item.done"}:
            index, item = event.get("output_index"), event.get("item")
            if (self.response_id is None or type(index) is not int or index < 0 or not isinstance(item, dict)
                    or not isinstance(item.get("id"), str) or not item["id"]):
                raise ValueError("Invalid output identity.")
            if item.get("type") not in {"message", "reasoning"} or (
                item["type"] == "message" and item.get("role") != "assistant"
            ):
                raise ValueError("Unexpected output item.")
            identity = (item["id"], item["type"], item.get("role"))
            if kind == "response.output_item.added":
                if index in self.added or any(value[0] == item["id"] for value in self.added.values()):
                    raise ValueError("Duplicate output item.")
                self.added[index] = identity
            else:
                if self.added.get(index) != identity or index in self.done:
                    raise ValueError("Unmatched completed output.")
                self.done[index] = item

    def complete(self, response):
        if not isinstance(response, dict) or (self.response_id is not None and response.get("id") != self.response_id):
            raise ValueError("Mismatched completed response.")
        if self.added:
            indices = list(range(len(self.added)))
            if sorted(self.added) != indices or sorted(self.done) != indices:
                raise ValueError("Unfinished output items.")
            output = [self.done[index] for index in indices]
            if response.get("output") == []:
                # Some subscription streams omit the repeated output in the
                # terminal response. Only bound output_item.done values qualify.
                if self.response_id is None:
                    raise ValueError("Missing response identity.")
                response = {**response, "output": output}
            elif response.get("output") != output:
                raise ValueError("Conflicting completed output.")
        return completed_refinement(response)


def read_completed(stream):
    """Require successful completion plus a full, validated assistant message."""
    size, data, output = 0, [], StreamOutput()
    while True:
        line = stream.readline(MAX_RESPONSE_BYTES + 1)
        size += len(line)
        if size > MAX_RESPONSE_BYTES:
            raise ValueError("Response exceeds the limit.")
        if not line:
            raise ValueError("The stream ended before completion.")
        line = line.decode("utf-8").rstrip("\r\n")
        if line.startswith("data:"):
            data.append(line[5:].lstrip(" "))
        elif not line and data:
            event = json.loads("\n".join(data))
            data = []
            if not isinstance(event, dict):
                raise ValueError("Invalid event.")
            output.observe(event)
            if event.get("type") == "response.completed":
                return output.complete(event.get("response"))
            if event.get("type") in {"error", "response.failed", "response.incomplete"}:
                raise RefinementError("The editing request did not complete.")


def request_refinement(payload, token, timeout):
    request = Request(ENDPOINT, data=json.dumps(payload, ensure_ascii=False).encode("utf-8"), method="POST",
                      headers={"Authorization": "Bearer " + token, "Content-Type": "application/json",
                               "Accept": "text/event-stream"})
    try:
        # The default proxy handler also honors native Windows static proxies.
        with build_opener(NoRedirect()).open(request, timeout=timeout) as response:
            # The subscription route was observed returning text/plain.
            # A successful, fully validated SSE completion is mandatory below;
            # a plain error message or non-stream JSON cannot become a revision.
            if response.headers.get_content_type() not in {"text/event-stream", "text/plain"}:
                raise ValueError("Expected a Responses event stream.")
            return read_completed(response)
    except HTTPError as error:
        reason = {401: "model_auth_required", 403: "model_access_denied", 429: "model_rate_limited"}.get(
            error.code, "model_request_failed")
        error.close()
        raise RefinementError("The editing API could not complete the request.", reason=reason) from None
    except (TimeoutError, URLError) as error:
        timed_out = isinstance(error, TimeoutError) or isinstance(getattr(error, "reason", None), TimeoutError)
        raise RefinementError("The editing API connection failed.",
                              reason="model_timeout" if timed_out else "model_request_failed") from None
    except (OSError, http.client.HTTPException) as error:
        raise RefinementError("The editing API connection failed.") from None


def configured_generator(settings, *, authorization=None):
    def generate(instructions, draft, schema):
        token = authorization.get("access_token") if isinstance(authorization, dict) else None
        if not isinstance(token, str) or not token.strip() or len(token) > 32768 or any(c.isspace() for c in token):
            raise RefinementError("Connect your ChatGPT plan in Word Refiner settings.", reason="model_auth_required")
        payload = {
            "model": settings.get("model", "gpt-6-luna"),
            "instructions": instructions,
            "input": [{"role": "user", "content": json.dumps({"draft": draft}, ensure_ascii=False)}],
            "store": False, "stream": True,
            "reasoning": {"effort": settings.get("model_reasoning_effort", "none")},
            "text": {"format": {"type": "json_schema", "name": "word_refiner", "strict": True, "schema": schema}},
        }
        timeout = settings.get("timeout_seconds", 60)
        result = queue.Queue(maxsize=1)

        def run():
            try:
                result.put((request_refinement(payload, token, timeout), None))
            except (RefinementError, ValueError, UnicodeError, RecursionError) as error:
                result.put((None, error))
            except Exception:
                result.put((None, RefinementError("The editing API request failed.")))

        # Bound the whole request, including a slow/dribbling stream. The private
        # one-request worker exits after returning; no model session is retained.
        worker = threading.Thread(target=run, daemon=True)
        worker.start()
        worker.join(timeout)
        if worker.is_alive():
            raise RefinementError("The refinement request timed out.", reason="model_timeout")
        value, error = result.get_nowait()
        if error:
            if isinstance(error, RefinementError):
                raise error
            raise RefinementError("The model returned an invalid refinement.", reason="invalid_model_output") from None
        return value

    return generate
