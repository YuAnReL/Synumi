"""Review a draft before its app-server request is forwarded to Codex."""

from contextlib import closing
import copy
import json
from pathlib import Path
import sqlite3
import time
import uuid

from .refinement import split_prompt
from .debug_snapshot import save_debug_prompt
from .word_refiner import PROJECT_ROOT, DEFAULT_DATABASE, capture_prompt, prepare_refinement, request_review, record_review, review_endpoint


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
    with closing(sqlite3.connect(database, timeout=1)) as connection:
        with connection:
            connection.execute("CREATE TABLE IF NOT EXISTS direct_approvals (message_id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, cwd TEXT NOT NULL, text TEXT NOT NULL, expires_at REAL NOT NULL)")
            connection.execute("DELETE FROM direct_approvals WHERE expires_at < ?", (time.time(),))
            connection.execute("INSERT INTO direct_approvals VALUES (?, ?, ?, ?, ?)", (message_id, session_id, str(Path(cwd).resolve()), split_prompt(text)[1], time.time() + 120))


def consume_approval(payload, database):
    """An approval permits exactly the selected text once, in its own thread."""
    if not all(isinstance(payload.get(field), str) for field in ("prompt", "cwd", "session_id", "turn_id")):
        return False
    try:
        # Checking background traffic must not create an empty capture database.
        with closing(sqlite3.connect(Path(database).resolve().as_uri() + "?mode=rw", uri=True, timeout=1)) as connection:
            with connection:
                connection.execute("BEGIN IMMEDIATE")
                row = connection.execute(
                    "SELECT message_id FROM direct_approvals WHERE session_id = ? AND cwd = ? AND text = ? AND expires_at >= ? ORDER BY message_id LIMIT 1",
                    (payload["session_id"], str(Path(payload["cwd"]).resolve()), split_prompt(payload["prompt"])[1], time.time()),
                ).fetchone()
                if row is None:
                    return False
                connection.execute("DELETE FROM direct_approvals WHERE message_id = ?", row)
                connection.execute("UPDATE messages SET turn_id = ? WHERE id = ?", (payload["turn_id"], row[0]))
                return True
    except sqlite3.OperationalError:
        return False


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
        if review_endpoint(endpoint, requires_refinement=True).get("protocol_version") != 3:
            raise SubmissionBlocked("Reload VS Code and start Word Refiner Message Review before using direct refinement.")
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
