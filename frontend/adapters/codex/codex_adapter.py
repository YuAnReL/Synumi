#!/usr/bin/python3
"""Forward Codex commands, reviewing user text before app-server submission."""

import json
import os
from pathlib import Path
import subprocess
import sys
import threading

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parents[3]))
    __package__ = "frontend.adapters.codex"

from .direct_refinement import SubmissionBlocked, in_project, prepare_submission
from backend.providers import load_settings
from backend.providers.codex import find_codex
from .submission_filter import should_review, thread_metadata
from .interaction import interaction_mode
from backend.paths import PROJECT_ROOT


def main(argv=None):
    arguments = list(sys.argv[1:] if argv is None else argv)
    settings = load_settings(PROJECT_ROOT / "word-refiner-settings.json")
    runtime = settings.get("codex_path") or find_codex()
    if Path(runtime).resolve() in (Path(__file__).resolve(), PROJECT_ROOT / "hooks" / "codex_adapter.py"):
        raise RuntimeError("The underlying Codex runtime must not be the Word Refiner adapter.")
    if "app-server" not in arguments:
        os.execv(runtime, [runtime, *arguments])
    environment = {**os.environ, "WORD_REFINER_DIRECT_ROOT": str(PROJECT_ROOT), "WORD_REFINER_REVIEW_OWNER": "adapter"}
    child = subprocess.Popen([runtime, *arguments], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=None, env=environment)
    child_lock = threading.Lock()
    output_lock = threading.Lock()
    state_lock = threading.Lock()
    threads = {}
    outgoing = {}
    pending = {}
    stopped = threading.Event()
    slots = threading.BoundedSemaphore(4)

    def write_client(value):
        with output_lock:
            sys.stdout.buffer.write(value)
            sys.stdout.buffer.flush()

    def forward(message):
        with child_lock:
            child.stdin.write((json.dumps(message, ensure_ascii=False) + "\n").encode("utf-8"))
            child.stdin.flush()

    def error(message, reason):
        write_client((json.dumps({"id": message["id"], "error": {"code": -32001, "message": reason}}) + "\n").encode())

    def relay_output():
        for line in child.stdout:
            try:
                message = json.loads(line)
                request_id = message.get("id")
                with state_lock:
                    request = outgoing.pop(request_id, None) if request_id is not None and "method" not in message else None
                    thread = message.get("result", {}).get("thread") if request is not None else message.get("params", {}).get("thread") if message.get("method") == "thread/started" else None
                    if isinstance(thread, dict) and isinstance(thread.get("id"), str):
                        threads[thread["id"]] = thread_metadata(thread, request, threads.get(thread["id"]))
            except (ValueError, TypeError, AttributeError):
                pass
            write_client(line)
        stopped.set()
        # Propagate a runtime crash even while the client keeps stdin open.
        os._exit(child.wait())

    def submit(message, cwd, cancel):
        try:
            revised = prepare_submission(message, cwd, cancelled=cancel)
            if stopped.is_set() or cancel.is_set():
                raise SubmissionBlocked("Word Refiner: submission cancelled.")
            forward(revised)
        except SubmissionBlocked as failure:
            error(message, str(failure))
        except Exception:
            error(message, "Word Refiner could not review this submission. It was not sent. Check the local review service, model settings, and local storage.")
        finally:
            with state_lock:
                pending.pop(message["id"], None)
            slots.release()

    threading.Thread(target=relay_output, daemon=True).start()
    try:
        for line in sys.stdin.buffer:
            if stopped.is_set():
                break
            try:
                message = json.loads(line)
            except ValueError:
                with child_lock:
                    child.stdin.write(line)
                    child.stdin.flush()
                continue
            if not isinstance(message, dict):
                continue
            params = message.get("params") if isinstance(message.get("params"), dict) else {}
            method = message.get("method")
            with state_lock:
                thread = threads.get(params.get("threadId"))
                cwd = params.get("cwd") or (thread or {}).get("cwd") or os.getcwd()
                if method == "turn/interrupt":
                    for thread_id, cancel in pending.values():
                        if thread_id == params.get("threadId"):
                            cancel.set()
                if method in ("thread/start", "thread/resume", "thread/fork", "thread/read") and "id" in message:
                    outgoing[message["id"]] = params
            # Temporary generation threads, agents and structured question replies
            # use this transport too; only composer drafts need a review.
            review_required = False
            if should_review(message, thread) and in_project(cwd):
                try:
                    review_required = interaction_mode(PROJECT_ROOT / "word-refiner-settings.json") != "shortcut"
                except (OSError, ValueError):
                    error(message, "Word Refiner could not read its interaction settings. Check the settings file and try again.")
                    continue
            if review_required:
                if not slots.acquire(blocking=False):
                    error(message, "Word Refiner already has four pending reviews. Try again after finishing one.")
                    continue
                cancel = threading.Event()
                with state_lock:
                    pending[message["id"]] = (params.get("threadId"), cancel)
                threading.Thread(target=submit, args=(message, cwd, cancel), daemon=True).start()
            else:
                forward(message)
    finally:
        stopped.set()
        with state_lock:
            for _, cancel in pending.values():
                cancel.set()
        with child_lock:
            child.stdin.close()
        try:
            child.wait(timeout=3)
        except subprocess.TimeoutExpired:
            child.terminate()
            child.wait(timeout=3)
    return child.returncode


if __name__ == "__main__":
    raise SystemExit(main())
