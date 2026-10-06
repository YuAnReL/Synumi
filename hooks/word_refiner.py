#!/usr/bin/env python3
"""Capture Codex prompts and optionally wait for a VS Code sending decision."""

import argparse
from contextlib import closing
from datetime import datetime, timezone
import http.client
import json
import os
from pathlib import Path
import shlex
import sqlite3
import subprocess
import sys
import uuid

if __package__ in (None, ""):
    # Codex invokes this file directly, including from other working directories.
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    __package__ = "hooks"

from .refinement import refine_prompt, split_prompt
from .debug_snapshot import save_debug_prompt


PROJECT_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_DATABASE = PROJECT_ROOT / "data" / "messages.sqlite3"


def capture_prompt(payload, database, review=False, settings_file=None):
    """Persist one UserPromptSubmit event, preserving the exact prompt text."""
    if not isinstance(payload, dict):
        raise ValueError("The hook payload must be a JSON object.")
    if payload.get("hook_event_name") != "UserPromptSubmit":
        return

    for field in ("session_id", "turn_id", "cwd", "prompt"):
        if not isinstance(payload.get(field), str):
            raise ValueError(f"The hook payload needs a string {field}.")
    if not payload["session_id"] or not payload["turn_id"]:
        raise ValueError("Session and turn IDs must not be empty.")

    database = Path(database)
    database.parent.mkdir(parents=True, exist_ok=True)
    # Independent hook processes can arrive together from multiple conversations.
    # SQLite serializes their transactions; each submission keeps its own row.
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute("BEGIN IMMEDIATE")
            connection.execute(
                """CREATE TABLE IF NOT EXISTS messages (
                    id INTEGER PRIMARY KEY,
                    captured_at TEXT NOT NULL,
                    session_id TEXT NOT NULL,
                    turn_id TEXT NOT NULL,
                    cwd TEXT NOT NULL,
                    prompt TEXT NOT NULL,
                    review_decision TEXT NOT NULL DEFAULT 'captured',
                    reviewed_at TEXT,
                    refined_prompt TEXT,
                    refinement_status TEXT NOT NULL DEFAULT 'not_requested',
                    refinement_error TEXT
                )"""
            )
            # Upgrade databases created by the original capture-only version.
            columns = {row[1] for row in connection.execute("PRAGMA table_info(messages)")}
            if "review_decision" not in columns:
                connection.execute("ALTER TABLE messages ADD COLUMN review_decision TEXT NOT NULL DEFAULT 'captured'")
            if "reviewed_at" not in columns:
                connection.execute("ALTER TABLE messages ADD COLUMN reviewed_at TEXT")
            for name, definition in (
                ("refined_prompt", "TEXT"),
                ("refinement_status", "TEXT NOT NULL DEFAULT 'not_requested'"),
                ("refinement_error", "TEXT"),
            ):
                if name not in columns:
                    connection.execute(f"ALTER TABLE messages ADD COLUMN {name} {definition}")
            cursor = connection.execute(
                """INSERT INTO messages
                    (captured_at, session_id, turn_id, cwd, prompt, review_decision)
                    VALUES (?, ?, ?, ?, ?, ?)""",
                (
                    datetime.now(timezone.utc).isoformat(),
                    payload["session_id"],
                    payload["turn_id"],
                    payload["cwd"],
                    payload["prompt"],
                    "pending" if review else "captured",
                ),
            )
            message_id = cursor.lastrowid
    save_debug_prompt(database, "original", payload["prompt"], settings_file)
    return message_id


def review_endpoint(endpoint_file, requires_refinement=False):
    """Validate the companion before starting a model request."""
    endpoint = json.loads(Path(endpoint_file).read_text(encoding="utf-8"))
    port = endpoint.get("port")
    token = endpoint.get("token")
    if (type(port) is not int or not 1 <= port <= 65535 or not isinstance(token, str)
            or len(token) != 64 or any(char not in "0123456789abcdef" for char in token)):
        raise ValueError("Invalid local review endpoint.")
    if requires_refinement and endpoint.get("protocol_version") not in (2, 3):
        raise ValueError("Reload VS Code to activate the updated refinement review extension.")
    return endpoint


def request_review(payload, endpoint_file, timeout, refinement=None, delivery_mode=None):
    """Wait for a fresh decision from the local VS Code companion extension."""
    endpoint = review_endpoint(endpoint_file, requires_refinement=refinement is not None)
    port, token = endpoint["port"], endpoint["token"]
    if delivery_mode == "direct" and endpoint.get("protocol_version") != 3:
        raise ValueError("Reload VS Code to activate direct refinement.")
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
            raise ValueError("The review extension did not accept the request.")
        result = json.loads(response.read(4097))
        revised_decision = "replace" if delivery_mode == "direct" else "copy"
        allowed = ("send", "cancel", revised_decision) if refinement and refinement["status"] == "success" else ("send", "cancel")
        if result.get("request_id") != request_id or result.get("decision") not in allowed:
            raise ValueError("The review response did not match this submission.")
        return result["decision"]
    finally:
        connection.close()


def record_review(database, message_id, decision):
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute(
                "UPDATE messages SET review_decision = ?, reviewed_at = ? WHERE id = ?",
                (decision, datetime.now(timezone.utc).isoformat(), message_id),
            )


def prepare_refinement(prompt, database, message_id, settings_file, include_ide_context=True):
    """Store the suggestion before review; never silently approve a failed edit."""
    from .model_provider import configured_generator, RefinementError
    _, original = split_prompt(prompt)
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute("UPDATE messages SET refinement_status = 'pending' WHERE id = ?", (message_id,))
    try:
        generator = configured_generator(settings_file)
        result = refine_prompt(prompt, generator)
        review = {"status": "success", "original_text": original, "refined_text": result.refined_text}
        revised = result.refined_prompt if include_ide_context else result.refined_text
        status, error = "success", None
    except (RefinementError, ValueError, OSError):
        revised, status, error = None, "error", "Check Word Refiner's model settings and connection, then retry. You can also choose Send original."
        review = {"status": status, "original_text": original, "error": error}
    with closing(sqlite3.connect(database, timeout=1.0)) as connection:
        with connection:
            connection.execute(
                "UPDATE messages SET refined_prompt = ?, refinement_status = ?, refinement_error = ? WHERE id = ?",
                (revised, status, error, message_id),
            )
    return review


def block_submission(reason):
    print(json.dumps({"decision": "block", "reason": reason}))
    return 0


def read_messages(database, limit=20, session_id=None):
    """Return the latest messages in capture order without creating a database."""
    database = Path(database)
    if not database.exists():
        return []
    query = "SELECT * FROM messages"
    parameters = []
    if session_id is not None:
        query += " WHERE session_id = ?"
        parameters.append(session_id)
    query += " ORDER BY id DESC LIMIT ?"
    parameters.append(limit)
    with closing(sqlite3.connect(database.resolve().as_uri() + "?mode=ro", uri=True)) as connection:
        connection.row_factory = sqlite3.Row
        rows = connection.execute(query, parameters).fetchall()
    return [dict(row) for row in reversed(rows)]


def hook_config(review=False, refine=False):
    """Generate a hook command with paths for this Python execution environment."""
    arguments = [sys.executable, str(Path(__file__).resolve()), "capture"]
    review = review or refine
    if review:
        arguments.append("--review")
    if refine:
        arguments.append("--refine")
    command = (
        subprocess.list2cmdline(arguments)
        if os.name == "nt"
        else shlex.join(arguments)
    )
    return {
        "description": "Refine and review messages before Codex processes them." if refine else "Review messages before Codex processes them." if review else "Save submitted prompts locally for Word Refiner.",
        "hooks": {
            "UserPromptSubmit": [
                {
                    "hooks": [
                        {
                            "type": "command",
                            "command": command,
                            "timeout": 450 if refine else 330 if review else 5,
                            "statusMessage": "Refining your message and waiting for your choice" if refine else "Waiting for your Word Refiner decision" if review else "Saving your message for Word Refiner",
                        }
                    ]
                }
            ]
        },
    }


def positive_integer(value):
    number = int(value)
    if number < 1:
        raise argparse.ArgumentTypeError("Use a positive number.")
    return number


def review_timeout(value):
    number = positive_integer(value)
    if number > 300:
        raise argparse.ArgumentTypeError("Review timeout must be between 1 and 300 seconds.")
    return number


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    capture = commands.add_parser("capture", help="Read one Codex hook event from stdin.")
    capture.add_argument("--db", type=Path, default=DEFAULT_DATABASE)
    capture.add_argument("--review", action="store_true", help="Wait for Send or Don't send in VS Code.")
    capture.add_argument("--refine", action="store_true", help="Refine with the configured LLM before review (implies --review).")
    capture.add_argument("--settings", type=Path, default=PROJECT_ROOT / "word-refiner-settings.json")
    capture.add_argument("--review-timeout", type=review_timeout, default=300)
    capture.add_argument("--review-endpoint", type=Path, help="Override the companion extension's endpoint file.")
    messages = commands.add_parser("messages", help="Print recent messages as JSON Lines.")
    messages.add_argument("--db", type=Path, default=DEFAULT_DATABASE)
    messages.add_argument("--limit", type=positive_integer, default=20)
    messages.add_argument("--session", help="Only show messages from this session ID.")
    config = commands.add_parser("hook-config", help="Generate Codex hooks.json for this location.")
    config.add_argument("--output", type=Path, help="Write a new file instead of stdout.")
    config.add_argument("--review", action="store_true", help="Generate a hook that waits for a sending decision.")
    config.add_argument("--refine", action="store_true", help="Generate an LLM refinement and review hook.")
    arguments = parser.parse_args(argv)

    if arguments.command == "capture":
        arguments.review = arguments.review or arguments.refine
        message_id = None
        try:
            payload = json.load(sys.stdin)
            if (os.environ.get("WORD_REFINER_DIRECT_ROOT") == str(PROJECT_ROOT)
                    and isinstance(payload, dict) and payload.get("hook_event_name") == "UserPromptSubmit"):
                from .direct_refinement import consume_approval, in_project
                if in_project(payload.get("cwd", "")):
                    if consume_approval(payload, arguments.db):
                        save_debug_prompt(arguments.db, "submitted", payload["prompt"], arguments.settings)
                        return 0
                    if os.environ.get("WORD_REFINER_REVIEW_OWNER") == "adapter":
                        # The adapter owns classification and blocks unapproved
                        # composer drafts before forwarding. Hook payloads lack
                        # that metadata, and subagents can share a parent session
                        # ID. Leave background work alone instead of re-reviewing
                        # it or treating a missing user approval as an error.
                        return 0
                    return block_submission("Word Refiner could not match this submission to a direct review approval. The message was blocked; check the adapter and retry.")
            if isinstance(payload, dict) and payload.get("hook_event_name") == "UserPromptSubmit" and isinstance(payload.get("prompt"), str):
                from .submission_filter import is_question_reply
                if is_question_reply(payload["prompt"]):
                    return 0
            message_id = capture_prompt(payload, arguments.db, review=arguments.review, settings_file=arguments.settings)
            if arguments.review and message_id is not None:
                endpoint_file = arguments.review_endpoint or arguments.db.parent / "review-server.json"
                review_endpoint(endpoint_file, requires_refinement=arguments.refine)
                refinement = prepare_refinement(payload["prompt"], arguments.db, message_id, arguments.settings) if arguments.refine else None
                decision = request_review(payload, endpoint_file, arguments.review_timeout, refinement)
                record_review(arguments.db, message_id, {"send": "approved", "copy": "copied", "cancel": "cancelled"}[decision])
                if decision == "copy":
                    return block_submission("Word Refiner copied the refined text to your clipboard and blocked the original. Paste the revision into Codex, submit again, and choose Send original if it looks right.")
                if decision != "send":
                    return block_submission("Word Refiner: this message was not sent because you cancelled or the review expired. Edit your draft and submit again when ready.")
        except (ValueError, OSError, sqlite3.Error, http.client.HTTPException, AttributeError):
            if arguments.review:
                if message_id is not None:
                    try:
                        record_review(arguments.db, message_id, "error")
                    except (OSError, sqlite3.Error):
                        pass
                return block_submission("Word Refiner could not complete review, so this message was not sent. Reload VS Code, run 'Word Refiner: Start Message Review' in the Command Palette, and submit again after checking local storage.")
            # Keep chatting possible even when local storage is unavailable. Never
            # echo the prompt in an error or return Codex's blocking exit code 2.
            print(json.dumps({
                "continue": True,
                "systemMessage": "Word Refiner could not save this message. Check the hook payload and local database access.",
            }))
        return 0

    try:
        if arguments.command == "messages":
            for message in read_messages(arguments.db, arguments.limit, arguments.session):
                print(json.dumps(message, ensure_ascii=False))
        else:
            content = json.dumps(hook_config(review=arguments.review, refine=arguments.refine), indent=2, ensure_ascii=False) + "\n"
            if arguments.output:
                # Never silently replace another tool's hooks.
                with arguments.output.open("x", encoding="utf-8") as output:
                    output.write(content)
                print(f"Created {arguments.output}")
            else:
                print(content, end="")
    except (OSError, sqlite3.Error) as error:
        print(f"Word Refiner: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    # Hook JSON and message output use UTF-8 even on Windows terminals.
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    raise SystemExit(main())
