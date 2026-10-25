#!/usr/bin/env python3
"""Capture Codex prompts and optionally wait for a VS Code sending decision."""

import argparse
import http.client
import json
import os
from pathlib import Path
import shlex
import sqlite3
import subprocess
import sys

if __package__ in (None, ""):
    # Native clients invoke this file directly, often from another directory.
    sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
    __package__ = "frontend.adapters.codex"

from backend.paths import PROJECT_ROOT, DEFAULT_DATABASE
from backend.storage.messages import capture_message, read_messages, record_review
from backend.storage.debug_snapshot import save_debug_prompt
from frontend.shared.review_client import review_endpoint, request_review
from .refinement import prepare_refinement
from .interaction import interaction_mode


def capture_prompt(payload, database, review=False, settings_file=None):
    """Validate a Codex hook event before passing its draft to storage."""
    if not isinstance(payload, dict):
        raise ValueError("The hook payload must be a JSON object.")
    if payload.get("hook_event_name") != "UserPromptSubmit":
        return

    for field in ("session_id", "turn_id", "cwd", "prompt"):
        if not isinstance(payload.get(field), str):
            raise ValueError(f"The hook payload needs a string {field}.")
    if not payload["session_id"] or not payload["turn_id"]:
        raise ValueError("Session and turn IDs must not be empty.")

    return capture_message(payload, database, review=review, settings_file=settings_file)


def block_submission(reason):
    print(json.dumps({"decision": "block", "reason": reason}))
    return 0


def hook_config(review=False, refine=False):
    """Generate a hook command with paths for this Python execution environment."""
    arguments = [sys.executable, str(PROJECT_ROOT / "hooks" / "word_refiner.py"), "capture"]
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
    capture.add_argument("--review-endpoint", type=Path, help="Override the local review service's endpoint file.")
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
            if interaction_mode(arguments.settings) == "shortcut":
                # This explicit mode reviews only the shortcut. Native sends and
                # background events need no capture, approval, or second review.
                return 0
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
                return block_submission("Word Refiner could not complete review, so this message was not sent. Check the compatible local review service, model settings, and local storage, then try again.")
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


def cli():
    # Hook JSON and message output use UTF-8 even on Windows terminals.
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    raise SystemExit(main())


if __name__ == "__main__":
    cli()
