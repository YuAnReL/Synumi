"""Identify chat drafts using the installed Codex client's protocol metadata."""

import json

from .refinement import split_prompt


COMPOSER_TRIGGERS = {"composer", "composer_queue_run_now"}
CHAT_THREAD_SOURCES = {None, "user", "code_review", "chatgpt_handoff"}
QUESTION_REPLY_START = "<send_user_message_question_reply>"
QUESTION_REPLY_END = "</send_user_message_question_reply>"
THREAD_FIELDS = ("id", "cwd", "ephemeral", "source", "parentThreadId", "threadSource", "agentRole", "agentNickname")


def thread_metadata(thread, request=None, previous=None):
    """Keep only routing metadata, never the returned conversation history."""
    metadata = dict(previous or {})
    if isinstance(request, dict):
        metadata.update({key: request[key] for key in ("cwd", "ephemeral", "threadSource") if key in request})
    metadata.update({key: thread[key] for key in THREAD_FIELDS if key in thread})
    return metadata


def is_question_reply(text):
    """Recognize the complete structured reply, rather than words in a draft."""
    body = split_prompt(text)[1].strip()
    if not body.startswith(QUESTION_REPLY_START) or not body.endswith(QUESTION_REPLY_END):
        return False
    try:
        answers = json.loads(body[len(QUESTION_REPLY_START):-len(QUESTION_REPLY_END)])
    except ValueError:
        return False
    if isinstance(answers, dict):
        answers = [answers]
    return isinstance(answers, list) and bool(answers) and all(
        isinstance(answer, dict) and all(isinstance(answer.get(key), str) for key in ("questionItemId", "question", "answer"))
        for answer in answers
    )


def is_background_thread(thread):
    if not thread:
        return False
    source = thread.get("source")
    return (
        thread.get("ephemeral") is True
        or bool(thread.get("parentThreadId") or thread.get("agentRole") or thread.get("agentNickname"))
        or isinstance(source, dict)  # Subagent/custom session origins.
        or source not in (None, "vscode", "appServer", "cli")
        or thread.get("threadSource") not in CHAT_THREAD_SOURCES
    )


def should_review(message, thread=None):
    """Only human text submissions enter refinement; all other traffic relays."""
    if message.get("method") not in ("turn/start", "turn/steer") or "id" not in message:
        return False
    params = message.get("params")
    if not isinstance(params, dict) or not isinstance(params.get("input"), list):
        return False
    if params.get("toolOutput") is not None or is_background_thread(thread):
        return False
    texts = [item.get("text") for item in params["input"] if isinstance(item, dict) and item.get("type") == "text"]
    if not any(isinstance(text, str) and text.strip() for text in texts):
        return False
    if len(texts) == 1 and isinstance(texts[0], str) and is_question_reply(texts[0]):
        return False
    trigger = params.get("turnTrigger")
    if trigger is not None:
        return isinstance(trigger, str) and trigger in COMPOSER_TRIGGERS
    # turn/steer has no turnTrigger field. Older turn/start clients may omit
    # it too. Only fall back inside a known, ordinary conversation.
    return bool(thread)
