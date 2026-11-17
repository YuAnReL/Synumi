import json
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading
import unittest

from frontend.adapters.codex import word_refiner


class AdapterTransportTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        runtime = self.root / "fake-codex.py"
        runtime.write_text(f"""import json, sys
for line in sys.stdin:
    m=json.loads(line)
    p=m.get('params', {{}})
    if m.get('method') in ('thread/start', 'thread/resume', 'thread/fork', 'thread/read'):
        thread={{'id': p.get('threadId', 'thread' if m['id'] == 1 else 'thread-' + str(m['id'])), 'cwd': p.get('cwd', {str(word_refiner.PROJECT_ROOT)!r})}}
        thread.update({{key: p[key] for key in ('ephemeral', 'threadSource') if key in p}})
        result={{'thread': thread}}
    elif m.get('method') == 'test/notifyAgent':
        print(json.dumps({{'method': 'thread/started', 'params': {{'thread': {{'id': 'agent', 'cwd': {str(word_refiner.PROJECT_ROOT)!r}, 'source': {{'subAgent': 'review'}}, 'parentThreadId': 'thread'}}}}}}), flush=True)
        result={{'echo': m}}
    else:
        result={{'echo': m}}
    if p.get('emitUserItems'):
        item={{'type': 'userMessage', 'id': 'server-user-message', 'clientId': p.get('clientUserMessageId'), 'content': p['input']}}
        for part in item['content']:
            if part['type'] == 'text': part.setdefault('text_elements', [])
            if part['type'] == 'image': part.setdefault('detail', None)
        for method in ('item/started', 'item/completed'):
            print(json.dumps({{'method': method, 'params': {{'threadId': p['threadId'], 'turnId': 'server-turn', 'item': item}}}}), flush=True)
    print(json.dumps({{'id': m.get('id'), 'result': result}}), flush=True)
""")
        gate = self.root / "gate"
        harness = self.root / "harness.py"
        harness.write_text(f"""import copy, subprocess, sys, time
from pathlib import Path
sys.path.insert(0, {str(word_refiner.PROJECT_ROOT)!r})
from frontend.adapters.codex import codex_adapter as adapter
from frontend.adapters.codex.direct_refinement import SubmissionBlocked
adapter.configured_runtime = lambda path: {str(runtime)!r}
popen = subprocess.Popen
adapter.subprocess.Popen = lambda argv, **kwargs: popen([sys.executable, *argv], **kwargs)
adapter.interaction_mode = lambda path: 'shortcut' if Path({str(self.root / 'shortcut-mode')!r}).exists() else 'submit'
def prepare(message, cwd, cancelled):
    if message['params']['input'][0]['text'] == 'cancel':
        raise SubmissionBlocked('cancelled by user')
    while not Path({str(gate)!r}).exists():
        if cancelled.is_set(): raise SubmissionBlocked('cancelled by interrupt')
        time.sleep(0.01)
    revised = copy.deepcopy(message)
    revised['params']['input'][0]['text'] = 'Revised sentence.'
    return revised
adapter.prepare_submission = prepare
adapter.main(['app-server'])
""")
        self.process = subprocess.Popen([sys.executable, str(harness)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        self.addCleanup(self.close)
        self.output = queue.Queue()
        threading.Thread(target=lambda: [self.output.put(json.loads(line)) for line in self.process.stdout], daemon=True).start()
        self.gate = gate

    def close(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            try: self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.process.stdout.close()
        self.process.stderr.close()

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def receive(self):
        return self.output.get(timeout=5)

    def submission(self, text, cwd=None):
        return {"id": 2, "method": "turn/start", "params": {"threadId": "thread", "turnTrigger": "composer", "cwd": cwd or str(word_refiner.PROJECT_ROOT), "input": [{"type": "text", "text": text}, {"type": "image", "url": "data:image"}]}}

    def test_backend_receives_only_the_approved_revision_and_other_rpc_stays_responsive(self):
        self.send({"id": 1, "method": "thread/start", "params": {"cwd": str(word_refiner.PROJECT_ROOT)}})
        self.assertEqual(self.receive()["id"], 1)
        request = self.submission("Original sentence.")
        self.send(request)
        self.send({"id": 3, "method": "account/read", "params": {}})
        self.assertEqual(self.receive()["id"], 3, 'Unrelated requests must keep working during review')
        with self.assertRaises(queue.Empty):
            self.output.get(timeout=0.1)
        self.gate.touch()
        echoed = self.receive()["result"]["echo"]
        self.assertEqual(echoed["params"]["input"][0]["text"], "Revised sentence.")
        self.assertEqual(echoed["params"]["input"][1:], request["params"]["input"][1:])

    def test_cancel_returns_an_rpc_error_without_forwarding_the_message(self):
        self.send(self.submission("cancel"))
        result = self.receive()
        self.assertEqual(result["id"], 2)
        self.assertEqual(result["error"]["code"], -32001)
        self.assertNotIn("result", result)

    def test_shortcut_mode_forwards_the_native_message_without_review_or_rewriting(self):
        (self.root / "shortcut-mode").touch()
        request = self.submission("Keep the native draft.")
        self.send(request)
        self.assertEqual(self.receive()["result"]["echo"], request)
        self.assertFalse(self.gate.exists())

    def test_backend_user_items_pass_through_without_extension_ui_markers(self):
        self.send({"id": 1, "method": "thread/start", "params": {"cwd": str(word_refiner.PROJECT_ROOT)}})
        self.receive()
        self.gate.touch()
        for method in ("turn/start", "turn/steer"):
            request = self.submission("I has a question.")
            request["method"] = method
            request["params"].update(clientUserMessageId="draft-" + method, emitUserItems=True)
            self.send(request)
            for event_method in ("item/started", "item/completed"):
                event = self.receive()
                self.assertEqual(event["method"], event_method)
                self.assertEqual(event["params"], {"threadId": "thread", "turnId": "server-turn", "item": {
                    "type": "userMessage", "id": "server-user-message", "clientId": request["params"]["clientUserMessageId"],
                    "content": [{"type": "text", "text": "Revised sentence.", "text_elements": []},
                                {"type": "image", "url": "data:image", "detail": None}]}})
            forwarded = self.receive()["result"]["echo"]
            self.assertNotIn("wordRefinerApproved", json.dumps(forwarded), "UI markers cannot be submitted to the model")

    def test_another_workspace_is_forwarded_without_review(self):
        request = self.submission("Other workspace", "/tmp")
        self.send(request)
        self.assertEqual(self.receive()["result"]["echo"], request)

    def test_interrupt_cancels_a_pending_draft(self):
        self.send(self.submission("Original sentence."))
        self.send({"id": 3, "method": "turn/interrupt", "params": {"threadId": "thread", "turnId": "turn"}})
        results = [self.receive(), self.receive()]
        blocked = next(item for item in results if item["id"] == 2)
        self.assertIn("error", blocked)

    def test_title_generation_passes_unchanged_while_a_user_review_is_pending(self):
        self.send(self.submission("Original sentence."))
        self.send({"id": 10, "method": "thread/start", "params": {"cwd": str(word_refiner.PROJECT_ROOT), "ephemeral": True, "threadSource": "thread_title"}})
        self.assertEqual(self.receive()["id"], 10)
        title = self.submission("Generate a concise UI title.")
        title["id"] = 11
        title["params"]["threadId"] = "thread-10"
        title["params"]["turnTrigger"] = "thread_title"
        self.send(title)
        self.assertEqual(self.receive()["result"]["echo"], title)
        self.gate.touch()
        self.assertEqual(self.receive()["result"]["echo"]["params"]["input"][0]["text"], "Revised sentence.")

    def test_ephemeral_fork_does_not_inherit_its_parent_conversations_review(self):
        self.send({"id": 1, "method": "thread/fork", "params": {"threadId": "fork", "cwd": str(word_refiner.PROJECT_ROOT), "ephemeral": True, "threadSource": "thread_description"}})
        self.receive()
        request = self.submission("Describe the task.")
        request["params"]["threadId"] = "fork"
        request["params"].pop("turnTrigger")
        self.send(request)
        self.assertEqual(self.receive()["result"]["echo"], request)

    def test_resumed_human_conversation_still_reviews_a_steering_message(self):
        self.send({"id": 1, "method": "thread/resume", "params": {"threadId": "thread", "cwd": str(word_refiner.PROJECT_ROOT)}})
        self.receive()
        request = self.submission("Please summarize the title.")
        request["method"] = "turn/steer"
        request["params"].pop("turnTrigger")
        request["params"]["expectedTurnId"] = "active-turn"
        self.send(request)
        with self.assertRaises(queue.Empty):
            self.output.get(timeout=0.1)
        self.gate.touch()
        self.assertEqual(self.receive()["result"]["echo"]["params"]["input"][0]["text"], "Revised sentence.")

    def test_backend_agent_notification_marks_its_inputs_as_background(self):
        self.send({"id": 1, "method": "test/notifyAgent", "params": {}})
        self.assertEqual(self.receive()["method"], "thread/started")
        self.assertEqual(self.receive()["id"], 1)
        request = self.submission("Review the parent task.")
        request["params"]["threadId"] = "agent"
        self.send(request)
        self.assertEqual(self.receive()["result"]["echo"], request)

    def test_question_responses_pass_unchanged_for_start_steer_and_server_rpc(self):
        reply = '<send_user_message_question_reply>\n[{"questionItemId":"question-1","question":"Which version?","answer":"First"}]\n</send_user_message_question_reply>'
        for method in ("turn/start", "turn/steer"):
            request = self.submission(reply)
            request["method"] = method
            self.send(request)
            self.assertEqual(self.receive()["result"]["echo"], request)
        response = {"id": "question-request", "result": {"answers": {"question-1": {"answers": ["First"]}}}}
        self.send(response)
        self.assertEqual(self.receive()["result"]["echo"], response)


if __name__ == "__main__":
    unittest.main()
