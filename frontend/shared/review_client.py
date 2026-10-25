"""Authenticated loopback client for the shared review service."""

import http.client
import json
from pathlib import Path
import uuid

from contracts import REVIEW_PROTOCOL_VERSION


def review_endpoint(endpoint_file, requires_refinement=False):
    """Validate the companion before starting a model request."""
    endpoint = json.loads(Path(endpoint_file).read_text(encoding="utf-8"))
    port = endpoint.get("port")
    token = endpoint.get("token")
    if (type(port) is not int or not 1 <= port <= 65535 or not isinstance(token, str)
            or len(token) != 64 or any(char not in "0123456789abcdef" for char in token)):
        raise ValueError("Invalid local review endpoint.")
    if requires_refinement and endpoint.get("protocol_version") not in (2, REVIEW_PROTOCOL_VERSION):
        raise ValueError("A compatible local refinement review service is required.")
    return endpoint



def request_review(payload, endpoint_file, timeout, refinement=None, delivery_mode=None):
    """Wait for a fresh decision from a compatible local review service."""
    endpoint = review_endpoint(endpoint_file, requires_refinement=refinement is not None)
    port, token = endpoint["port"], endpoint["token"]
    if delivery_mode == "direct" and endpoint.get("protocol_version") != REVIEW_PROTOCOL_VERSION:
        raise ValueError("A protocol-compatible local review service is required for direct refinement.")
    request_id = str(uuid.uuid4())
    request = {
        "request_id": request_id,
        "session_id": payload["session_id"],
        "turn_id": payload["turn_id"],
        "cwd": payload["cwd"],
        "prompt": payload["prompt"],
        "timeout_seconds": timeout,
    }
    if refinement is not None:
        request["refinement"] = refinement
    if delivery_mode:
        request["delivery_mode"] = delivery_mode
    body = json.dumps(request, ensure_ascii=False).encode("utf-8")
    # Connect directly to loopback; do not use proxy settings or an arbitrary URL.
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout + 2)
    try:
        connection.request("POST", "/review", body=body, headers={
            "Content-Type": "application/json",
            "Authorization": "Bearer " + token,
        })
        response = connection.getresponse()
        if response.status != 200:
            raise ValueError("The local review service did not accept the request.")
        result = json.loads(response.read(4097))
        revised_decision = "replace" if delivery_mode == "direct" else "copy"
        allowed = ("send", "cancel", revised_decision) if refinement and refinement["status"] == "success" else ("send", "cancel")
        if result.get("request_id") != request_id or result.get("decision") not in allowed:
            raise ValueError("The review response did not match this submission.")
        return result["decision"]
    finally:
        connection.close()
