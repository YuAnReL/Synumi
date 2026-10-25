import io
import json
from copy import deepcopy
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import tempfile
import threading
import unittest
from unittest.mock import patch
from urllib.request import ProxyHandler, build_opener

from backend.api.refine_draft import check_backend, prepare_draft, main
from backend.providers import load_settings, RefinementError
from backend.providers.openai_chatgpt import NoRedirect, read_completed
from backend.refinement.core import INSTRUCTIONS, OUTPUT_SCHEMA


def completed(text):
    return {"type": "response.completed", "response": {"status": "completed", "output": [
        {"type": "message", "role": "assistant", "status": "completed",
         "content": [{"type": "output_text", "text": json.dumps({"refined_text": text})}]}]}}


def stream(event):
    return b"data: " + json.dumps(event).encode("utf-8") + b"\n\n"


def item_events(text, *, repeat_output=False):
    terminal = completed(text)
    terminal["response"]["id"] = "resp_synthetic"
    item = terminal["response"]["output"][0]
    item["id"] = "msg_synthetic"
    events = [
        {"type": "response.created", "response": {"id": "resp_synthetic", "status": "in_progress", "output": []}},
        {"type": "response.output_item.added", "output_index": 0,
         "item": {"id": item["id"], "type": "message", "role": "assistant", "status": "in_progress", "content": []}},
        {"type": "response.output_text.delta", "output_index": 0, "item_id": item["id"],
         "content_index": 0, "delta": item["content"][0]["text"]},
        {"type": "response.output_item.done", "output_index": 0, "item": deepcopy(item)},
        terminal,
    ]
    if not repeat_output:
        terminal["response"]["output"] = []
    return events


class ChatgptProviderTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.settings = Path(temporary.name) / "settings.json"
        self.settings.write_text(json.dumps({"provider": "openai_chatgpt", "timeout_seconds": 3}))
        self.requests = []
        self.http_status = 200
        self.content_type = "text/event-stream"
        self.reply = None
        self.item_stream = False
        owner = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *_args):
                pass

            def do_GET(self):
                owner.requests.append({"path": self.path})
                self.send_response(404)
                self.end_headers()

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                owner.requests.append({"path": self.path, "body": body, "authorization": self.headers.get("Authorization")})
                self.send_response(owner.http_status)
                self.send_header("Content-Type", owner.content_type)
                if owner.http_status == 302:
                    self.send_header("Location", "/must-not-follow")
                self.end_headers()
                masked = json.loads(body["input"][0]["content"])["draft"]
                events = item_events(masked.replace("helps", "help")) if owner.item_stream else [completed(masked.replace("helps", "help"))]
                self.wfile.write(owner.reply if owner.reply is not None else b"".join(stream(event) for event in events))

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        endpoint = "http://127.0.0.1:%d/responses" % server.server_address[1]
        self.addCleanup(patch.stopall)
        patch("backend.providers.openai_chatgpt.ENDPOINT", endpoint).start()
        patch("backend.providers.openai_chatgpt.build_opener", side_effect=lambda *_: build_opener(ProxyHandler({}), NoRedirect())).start()

    def refine(self, text="Can you helps me with `x = 1` and /tmp/demo.py? 中文保持不变"):
        return prepare_draft(text, self.settings, authorization={"access_token": "synthetic-token"})

    def test_direct_api_request_is_isolated_and_preserves_protected_content(self):
        with patch("backend.providers.codex.find_codex", side_effect=AssertionError("Must not use Codex")):
            self.assertEqual(check_backend(self.settings), {"status": "ready", "provider": "openai_chatgpt", "model": "gpt-6-luna"})
            self.assertFalse(self.requests)
            result = self.refine()
        self.assertEqual(result["status"], "success")
        self.assertEqual(result["refined_text"], result["original_text"].replace("helps", "help"))
        request = self.requests[0]
        self.assertEqual(request["authorization"], "Bearer synthetic-token")
        body = request["body"]
        self.assertEqual(set(body), {"model", "instructions", "input", "store", "stream", "reasoning", "text"})
        self.assertEqual(body["instructions"], INSTRUCTIONS)
        self.assertEqual(body["model"], "gpt-6-luna")
        self.assertEqual(body["reasoning"], {"effort": "none"})
        self.assertIs(body["store"], False)
        self.assertIs(body["stream"], True)
        self.assertEqual(body["text"]["format"], {"type": "json_schema", "name": "word_refiner", "strict": True, "schema": OUTPUT_SCHEMA})
        self.assertNotIn("synthetic-token", json.dumps(body))
        self.assertNotIn("/tmp/demo.py", json.dumps(body))
        self.assertEqual(len(self.requests), 1)

    def test_explicit_model_effort_and_legacy_codex_path_do_not_require_codex(self):
        self.settings.write_text(json.dumps({"provider": "openai_chatgpt", "model": "available-model",
                                            "model_reasoning_effort": "low", "codex_path": "obsolete-missing-file"}))
        self.assertEqual(load_settings(self.settings)["provider"], "openai_chatgpt")
        self.assertEqual(self.refine()["status"], "success")
        self.assertEqual(self.requests[0]["body"]["model"], "available-model")
        self.assertEqual(self.requests[0]["body"]["reasoning"], {"effort": "low"})

    def test_subscription_plain_text_header_accepts_only_a_completed_valid_sse_refinement(self):
        self.content_type = "text/plain; charset=utf-8"
        result = self.refine()
        self.assertEqual(result["status"], "success")
        self.assertEqual(result["refined_text"], result["original_text"].replace("helps", "help"))

    def test_completed_items_supply_omitted_terminal_output_and_preserve_literals_and_chinese(self):
        self.content_type = "text/plain; charset=utf-8"
        self.item_stream = True
        result = self.refine()
        self.assertEqual(result["status"], "success")
        self.assertEqual(result["refined_text"], result["original_text"].replace("helps", "help"))
        unchanged = self.refine("测试")
        self.assertEqual(unchanged["status"], "success")
        self.assertEqual(unchanged["refined_text"], "测试")
        self.assertEqual(len(self.requests), 2)

    def test_repeated_terminal_output_must_match_the_completed_items(self):
        events = item_events("Hello", repeat_output=True)
        self.assertEqual(read_completed(io.BytesIO(b"".join(map(stream, events)))), {"refined_text": "Hello"})
        events[-1]["response"]["output"][0]["content"][0]["text"] = '{"refined_text":"Conflicting output"}'
        with self.assertRaises(ValueError):
            read_completed(io.BytesIO(b"".join(map(stream, events))))

    def test_reasoning_items_retain_their_indices_without_becoming_editable_output(self):
        events = item_events("Hello")
        events[1]["output_index"] = events[2]["output_index"] = events[3]["output_index"] = 1
        added = {"type": "response.output_item.added", "output_index": 0,
                 "item": {"id": "reasoning_synthetic", "type": "reasoning", "summary": []}}
        done = {**added, "type": "response.output_item.done"}
        events[1:1] = [added, done]
        self.assertEqual(read_completed(io.BytesIO(b"".join(map(stream, events)))), {"refined_text": "Hello"})

    def test_item_stream_requires_bound_complete_unambiguous_output_and_a_successful_terminal_event(self):
        baseline = item_events("Hello")
        cases = {}
        cases["no terminal success"] = baseline[:-1]
        cases["delta only"] = [baseline[0], baseline[2], baseline[-1]]
        cases["no response identity"] = baseline[1:]
        cases["late response identity"] = [*baseline[1:4], baseline[0], baseline[-1]]
        cases["no added item"] = [baseline[0], *baseline[2:]]
        cases["no done item"] = [*baseline[:3], baseline[-1]]
        cases["duplicate done"] = [*baseline[:4], baseline[3], baseline[-1]]
        cases["duplicate added"] = [*baseline[:2], baseline[1], *baseline[2:]]
        for name, mutate in (
            ("wrong response", lambda e: e[-1]["response"].update(id="resp_other")),
            ("response changed during stream", lambda e: e.insert(1, {"type": "response.in_progress", "response": {"id": "resp_other"}})),
            ("wrong item", lambda e: e[3]["item"].update(id="msg_other")),
            ("wrong index", lambda e: e[3].update(output_index=1)),
            ("boolean index", lambda e: e[1].update(output_index=False)),
            ("index gap", lambda e: (e[1].update(output_index=1), e[3].update(output_index=1))),
            ("unfinished message", lambda e: e[3]["item"].update(status="in_progress")),
            ("missing message status", lambda e: e[3]["item"].pop("status")),
            ("wrong role", lambda e: e[3]["item"].update(role="user")),
            ("unexpected tool", lambda e: e[1]["item"].update(type="function_call")),
            ("refusal", lambda e: e[3]["item"].update(content=[{"type": "refusal", "refusal": "private refusal"}])),
            ("invalid refinement JSON", lambda e: e[3]["item"]["content"][0].update(text="private output")),
            ("incomplete response", lambda e: e[-1]["response"].update(status="incomplete")),
            ("terminal error", lambda e: e[-1]["response"].update(error={"message": "private failure"})),
            ("failed event", lambda e: e[-1].update(type="response.failed")),
            ("incomplete event", lambda e: e[-1].update(type="response.incomplete")),
        ):
            events = deepcopy(baseline)
            mutate(events)
            cases[name] = events
        # Two completed messages or one reused ID cannot become one suggestion.
        for same_id in (False, True):
            events = deepcopy(baseline)
            added, done = deepcopy(events[1]), deepcopy(events[3])
            added["output_index"] = done["output_index"] = 1
            if not same_id:
                added["item"]["id"] = done["item"]["id"] = "msg_second"
            events[-1:-1] = [added, done]
            cases["reused item ID" if same_id else "multiple messages"] = events
        for name, events in cases.items():
            with self.subTest(case=name), self.assertRaises((ValueError, RefinementError)):
                read_completed(io.BytesIO(b"".join(map(stream, events))))

    def test_completed_item_does_not_bypass_schema_or_protected_content_validation(self):
        self.reply = b"".join(map(stream, item_events("Dropped the protected literal")))
        result = self.refine()
        self.assertEqual(result["reason"], "invalid_model_output")
        self.assertNotIn("refined_text", result)
        events = item_events("Hello")
        events[3]["item"]["content"][0]["text"] = '{"refined_text":"Hello","extra":true}'
        self.reply = b"".join(map(stream, events))
        result = self.refine("Hello")
        self.assertEqual(result["reason"], "invalid_model_output")
        self.assertNotIn("refined_text", result)

    def test_plain_text_errors_partial_streams_and_damaged_content_never_become_suggestions(self):
        self.content_type = "text/plain; charset=utf-8"
        original = "Can you helps me with `x = 1`?"
        for reply in (b"private upstream error synthetic-token", b'{"refined_text":"Not an SSE stream"}',
                      stream({"type": "response.output_text.delta", "delta": "partial output"}),
                      stream({"type": "response.failed", "response": {"error": "private failure"}}),
                      stream(completed("Dropped the protected literal"))):
            with self.subTest(case=type(reply).__name__, length=len(reply)):
                self.reply = reply
                result = self.refine(original)
                self.assertEqual(result["status"], "error")
                self.assertEqual(result["original_text"], original)
                self.assertNotIn("refined_text", result)
                self.assertNotIn("private", json.dumps(result))
                self.assertNotIn("synthetic-token", json.dumps(result))

    def test_other_content_types_remain_rejected_even_when_the_body_looks_like_sse(self):
        for content_type in ("text/html", "application/json", "application/octet-stream"):
            with self.subTest(content_type=content_type):
                self.content_type = content_type
                result = self.refine()
                self.assertEqual(result["reason"], "invalid_model_output")
                self.assertNotIn("refined_text", result)

    def test_missing_authorization_does_not_make_a_request(self):
        for authorization in (None, {}, {"access_token": ""}, {"access_token": "secret\r\nvalue"}):
            with self.subTest(authorization_type=type(authorization).__name__):
                result = prepare_draft("Hello", self.settings, authorization=authorization)
                self.assertEqual(result["reason"], "model_auth_required")
                self.assertNotIn("refined_text", result)
        self.assertFalse(self.requests)

    def test_api_errors_are_safe_and_are_not_retried_or_redirected(self):
        self.reply = b"private model logs and synthetic-token"
        for status, reason in ((401, "model_auth_required"), (403, "model_access_denied"),
                               (429, "model_rate_limited"), (500, "model_request_failed"), (302, "model_request_failed")):
            self.http_status = status
            with self.subTest(status=status):
                result = self.refine()
                self.assertEqual(result["reason"], reason)
                self.assertNotIn("refined_text", result)
                self.assertNotIn("synthetic-token", json.dumps(result))
        self.assertEqual(len(self.requests), 5)
        self.assertTrue(all(item["path"] == "/responses" for item in self.requests))

    def test_partial_failed_refused_or_unexpected_output_never_becomes_a_suggestion(self):
        refusal = completed("Hello")
        refusal["response"]["output"][0]["content"] = [{"type": "refusal", "refusal": "private output"}]
        tool = completed("Hello")
        tool["response"]["output"].append({"type": "function_call", "name": "unexpected"})
        unfinished = completed("Hello")
        unfinished["response"]["status"] = "incomplete"
        bodies = [b"data: not-json\n\n", b"data: {}\n\n", stream(refusal), stream(tool), stream(unfinished),
                  stream({"type": "response.output_text.delta", "delta": '{"refined_text":"partial"}'}),
                  stream({"type": "response.failed", "response": {"error": "private output"}}),
                  stream(completed("Dropped the protected literal"))]
        for reply in bodies:
            self.reply = reply
            with self.subTest(case=bodies.index(reply)):
                result = self.refine()
                self.assertEqual(result["status"], "error")
                self.assertNotIn("refined_text", result)
                self.assertNotIn("private output", json.dumps(result))

    def test_stream_finishes_at_completed_event_without_waiting_for_eof(self):
        class Stream(io.BytesIO):
            def readline(self, *args):
                value = super().readline(*args)
                if not value:
                    raise AssertionError("Must return before reading EOF")
                return value
        self.assertEqual(read_completed(Stream(b": ping\r\n\r\n" + stream(completed("Hello")))), {"refined_text": "Hello"})
        with patch("backend.providers.openai_chatgpt.MAX_RESPONSE_BYTES", 10), self.assertRaises(ValueError):
            read_completed(io.BytesIO(b"data: " + b"x" * 20))

    def test_whole_request_deadline_bounds_a_slow_stream(self):
        from backend.providers.openai_chatgpt import configured_generator as factory
        release = threading.Event()
        def slow(*_args):
            release.wait(2)
            return {"refined_text": "Hello"}
        try:
            with patch("backend.providers.openai_chatgpt.request_refinement", side_effect=slow), self.assertRaises(RefinementError) as error:
                factory({"timeout_seconds": 0.02}, authorization={"access_token": "synthetic-token"})(INSTRUCTIONS, "Hello", OUTPUT_SCHEMA)
            self.assertEqual(error.exception.reason, "model_timeout")
        finally:
            release.set()

    def test_private_worker_authorization_is_not_echoed(self):
        from contextlib import redirect_stdout
        output = io.StringIO()
        stdin = io.TextIOWrapper(io.BytesIO(json.dumps({"text": "Can you helps me?",
            "authorization": {"access_token": "synthetic-token"}}).encode()))
        with patch("sys.stdin", stdin), redirect_stdout(output):
            self.assertEqual(main(["--settings", str(self.settings)]), 0)
        result = json.loads(output.getvalue())
        self.assertEqual(result["refinement"]["refined_text"], "Can you help me?")
        self.assertNotIn("synthetic-token", output.getvalue())


if __name__ == "__main__":
    unittest.main()
