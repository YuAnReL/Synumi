"""Review a draft before its app-server request is forwarded to Codex."""

import copy
import json
from pathlib import Path
import uuid

from .prompt import split_prompt
from .refinement import prepare_refinement
from backend.storage.debug_snapshot import save_debug_prompt
from backend.paths import PROJECT_ROOT, DEFAULT_DATABASE
from backend.storage.messages import record_review
from backend.reviews.approvals import create_approval as store_approval, consume_approval as consume_stored_approval
from contracts import REVIEW_PROTOCOL_VERSION
from frontend.shared.review_client import request_review, review_endpoint
from .word_refiner import capture_prompt


class SubmissionBlocked(Exception):
    pass


def in_project(cwd):
    if not isinstance(cwd, str) or not cwd or not Path(cwd).is_absolute():
        return False
    return Path(cwd).resolve().is_relative_to(PROJECT_ROOT)


def include_ide_context(settings_file):
    """IDE metadata is omitted unless it is explicitly enabled locally."""
    try:
        settings = json.loads(Path(settings_file).read_text(encoding="utf-8"))
        return isinstance(settings, dict) and settings.get("include_ide_context") is True
    except (OSError, ValueError):
        # A model configuration error can still offer Send original. Keep that
        # choice available, using the default of omitting IDE metadata.
        return False


def create_approval(database, message_id, session_id, cwd, text):
    return store_approval(database, message_id, session_id, cwd, split_prompt(text)[1])


def consume_approval(payload, database):
    if not isinstance(payload.get("prompt"), str):
        return False
    return consume_stored_approval({**payload, "prompt": split_prompt(payload["prompt"])[1]}, database)


def prepare_submission(message, cwd, database=DEFAULT_DATABASE, settings=None, cancelled=None):
    """Preserve the RPC envelope and attachments; replace only approved prose."""
    params = message.get("params")
    if not isinstance(params, dict) or not isinstance(params.get("threadId"), str):
        raise SubmissionBlocked("Word Refiner could not identify the destination conversation.")
    inputs = params.get("input")
    if not isinstance(inputs, list):
        raise SubmissionBlocked("Word Refiner could not read this draft.")
    indices = [index for index, item in enumerate(inputs) if isinstance(item, dict) and item.get("type") == "text"]
    if len(indices) != 1 or not isinstance(inputs[indices[0]].get("text"), str):
        raise SubmissionBlocked("Direct refinement currently requires one text draft. The message was not sent.")
    def check_cancelled():
        if cancelled is not None and cancelled.is_set():
            raise SubmissionBlocked("Word Refiner: submission cancelled.")
    check_cancelled()
    endpoint = PROJECT_ROOT / "data/review-server.json"
    prompt = inputs[indices[0]]["text"]
    payload = {"hook_event_name": "UserPromptSubmit", "session_id": params["threadId"], "turn_id": "review-" + str(uuid.uuid4()), "cwd": cwd, "prompt": prompt}
    settings_file = settings or PROJECT_ROOT / "word-refiner-settings.json"
    message_id = capture_prompt(payload, database, review=True, settings_file=settings_file)
    try:
        if review_endpoint(endpoint, requires_refinement=True).get("protocol_version") != REVIEW_PROTOCOL_VERSION:
            raise SubmissionBlocked("Start a compatible local review service before using direct refinement. The retired VS Code extension is no longer included.")
        keep_context = include_ide_context(settings_file)
        prefix, original_text = split_prompt(prompt)
        refinement = prepare_refinement(prompt, database, message_id, settings_file, include_ide_context=keep_context)
        check_cancelled()
        decision = request_review(payload, endpoint, 300, refinement, delivery_mode="direct")
        check_cancelled()
        if decision == "cancel":
            record_review(database, message_id, "cancelled")
            raise SubmissionBlocked("Word Refiner: you chose not to send this message.")
        selected = (prefix if keep_context else "") + (refinement["refined_text"] if decision == "replace" else original_text)
        revised = copy.deepcopy(message)
        revised["params"]["input"][indices[0]]["text"] = selected
        # Character positions in text_elements refer to the original draft.
        # Avoid stale offsets when the text length changes.
        if selected != prompt and revised["params"]["input"][indices[0]].get("text_elements"):
            raise SubmissionBlocked("This draft contains embedded text elements that cannot yet be rewritten safely.")
        create_approval(database, message_id, params["threadId"], cwd, selected)
        record_review(database, message_id, "sent_refined" if decision == "replace" else "approved")
        save_debug_prompt(database, "approved", selected, settings_file)
        return revised
    except SubmissionBlocked:
        record_review(database, message_id, "cancelled")
        raise
    except Exception:
        record_review(database, message_id, "error")
        raise
