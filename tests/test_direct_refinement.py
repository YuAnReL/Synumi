from contextlib import redirect_stdout
import copy
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from frontend.adapters.codex import direct_refinement as direct
from frontend.adapters.codex import word_refiner


class DirectRefinementTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.db = Path(self.temporary.name) / "messages.sqlite3"
        self.settings = Path(self.temporary.name) / "settings.json"
        self.settings.write_text(json.dumps({"debug": True}))
        self.cwd = str(word_refiner.PROJECT_ROOT)
        self.prompt = "# Context from my IDE setup:\n\n## Active file: code.py\n\n## My request:\nCan you checks this?"
        self.message = {"id": 42, "method": "turn/start", "params": {"threadId": "thread-one", "cwd": self.cwd, "model": "existing-model", "input": [{"type": "text", "text": self.prompt, "text_elements": []}, {"type": "image", "url": "data:example"}, {"type": "skill", "name": "example", "path": "/example"}]}}

    def prepare(self, decision="replace", message=None):
        def refine(prompt, database, message_id, settings, include_ide_context=True):
            original = direct.split_prompt(prompt)[1]
            return {"status": "success", "original_text": original, "refined_text": original.replace("checks", "check")}
        with patch("frontend.adapters.codex.direct_refinement.review_endpoint", return_value={"protocol_version": 3}), patch("frontend.adapters.codex.direct_refinement.prepare_refinement", side_effect=refine), patch("frontend.adapters.codex.direct_refinement.request_review", return_value=decision):
            return direct.prepare_submission(message or self.message, self.cwd, database=self.db, settings=self.settings)

    def test_selected_revision_replaces_only_the_text(self):
        before = copy.deepcopy(self.message)
        revised = self.prepare()
        self.assertEqual(self.message, before)
        self.assertEqual(revised["params"]["input"][0]["text"], "Can you check this?")
        self.assertEqual(revised["params"]["input"][1:], self.message["params"]["input"][1:])
        self.assertEqual(revised["params"]["model"], "existing-model")
        self.assertEqual((revised["id"], revised["method"]), (42, "turn/start"))
        self.assertEqual(word_refiner.read_messages(self.db)[0]["review_decision"], "sent_refined")

    def test_original_choice_omits_ide_context_and_preserves_typed_text_and_attachments(self):
        expected = copy.deepcopy(self.message)
        expected["params"]["input"][0]["text"] = "Can you checks this?"
        self.assertEqual(self.prepare("send"), expected)

    def test_ide_context_can_be_explicitly_restored(self):
        self.settings.write_text(json.dumps({"debug": True, "include_ide_context": True}))
        self.assertEqual(self.prepare("send"), self.message)
        self.assertEqual(self.prepare()["params"]["input"][0]["text"], self.prompt.replace("checks", "check"))

    def test_plain_text_and_headings_inside_user_text_stay_intact(self):
        prompt = "  Please explain this:\n## My request:\nexample\n"
        message = copy.deepcopy(self.message)
        message["params"]["input"][0]["text"] = prompt
        self.assertEqual(self.prepare("send", message), message)

    def test_real_refinement_stores_and_forwards_only_the_approved_sentence(self):
        def generate(instructions, draft, schema):
            self.assertEqual(draft, "Can you checks this?")
            self.assertNotIn("code.py", draft)
            self.assertNotIn("Context from my IDE", draft)
            return {"refined_text": "Can you check this?"}
        with patch("frontend.adapters.codex.direct_refinement.review_endpoint", return_value={"protocol_version": 3}), patch("backend.providers.configured_generator", return_value=generate), patch("frontend.adapters.codex.direct_refinement.request_review", return_value="replace"):
            revised = direct.prepare_submission(self.message, self.cwd, database=self.db, settings=self.settings)
        self.assertEqual(revised["params"]["input"][0]["text"], "Can you check this?")
        stored, = word_refiner.read_messages(self.db)
        self.assertEqual(stored["prompt"], self.prompt)
        self.assertEqual(stored["refined_prompt"], "Can you check this?")
        self.assertEqual(stored["refinement_status"], "success")

    def test_failed_refinement_can_send_original_without_ide_context(self):
        from backend.providers import RefinementError
        with patch("frontend.adapters.codex.direct_refinement.review_endpoint", return_value={"protocol_version": 3}), patch("backend.providers.configured_generator", side_effect=RefinementError("unavailable")), patch("frontend.adapters.codex.direct_refinement.request_review", return_value="send"):
            revised = direct.prepare_submission(self.message, self.cwd, database=self.db, settings=self.settings)
        self.assertEqual(revised["params"]["input"][0]["text"], "Can you checks this?")
        self.assertEqual(word_refiner.read_messages(self.db)[0]["review_decision"], "approved")

    def test_cancellation_never_creates_an_approval(self):
        with self.assertRaises(direct.SubmissionBlocked):
            self.prepare("cancel")
        row = word_refiner.read_messages(self.db)[0]
        self.assertEqual(row["review_decision"], "cancelled")
        payload = {"session_id": "thread-one", "turn_id": "turn", "cwd": self.cwd, "prompt": self.prompt}
        self.assertFalse(direct.consume_approval(payload, self.db))

    def test_approval_is_bound_to_text_thread_workspace_and_one_use(self):
        revised = self.prepare()
        payload = {"session_id": "thread-one", "turn_id": "real-turn", "cwd": self.cwd, "prompt": revised["params"]["input"][0]["text"]}
        for wrong in ({"session_id": "another-thread"}, {"cwd": "/tmp"}, {"prompt": "Different text"}):
            self.assertFalse(direct.consume_approval({**payload, **wrong}, self.db))
        self.assertTrue(direct.consume_approval(payload, self.db))
        self.assertFalse(direct.consume_approval(payload, self.db))
        rows = word_refiner.read_messages(self.db)
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["turn_id"], "real-turn")

    def test_real_hook_consumes_direct_approval_without_duplicate_refinement(self):
        revised = self.prepare()
        debug = self.db.parent / "debug"
        self.assertEqual((debug / "original-prompt.txt").read_bytes(), self.prompt.encode("utf-8"))
        self.assertEqual((debug / "approved-prompt.txt").read_bytes(), revised["params"]["input"][0]["text"].encode("utf-8"))
        payload = {"hook_event_name": "UserPromptSubmit", "session_id": "thread-one", "turn_id": "real-turn", "cwd": self.cwd, "prompt": revised["params"]["input"][0]["text"]}
        output = io.StringIO()
        with patch.dict("os.environ", {"WORD_REFINER_DIRECT_ROOT": self.cwd}), patch("sys.stdin", io.StringIO(json.dumps(payload))), redirect_stdout(output):
            result = word_refiner.main(["capture", "--refine", "--db", str(self.db), "--settings", str(self.settings)])
        self.assertEqual(result, 0)
        self.assertEqual(output.getvalue(), "")
        self.assertEqual(len(word_refiner.read_messages(self.db)), 1)
        self.assertEqual((debug / "codex-prompt.txt").read_bytes(), payload["prompt"].encode("utf-8"))

    def test_unwritable_debug_output_does_not_change_the_sending_choice(self):
        (self.db.parent / "debug").write_text("not a directory")
        with self.assertRaises(direct.SubmissionBlocked):
            self.prepare("cancel")
        self.assertEqual(word_refiner.read_messages(self.db)[0]["review_decision"], "cancelled")
        revised = self.prepare()
        self.assertEqual(revised["params"]["input"][0]["text"], "Can you check this?")
        self.assertEqual(word_refiner.read_messages(self.db)[-1]["review_decision"], "sent_refined")

    def test_adapter_owned_hook_skips_background_inputs_without_storage_or_review(self):
        payload = {"hook_event_name": "UserPromptSubmit", "session_id": "thread-one", "turn_id": "background-turn", "cwd": self.cwd, "prompt": "Summarize the title."}
        output = io.StringIO()
        with patch.dict("os.environ", {"WORD_REFINER_DIRECT_ROOT": self.cwd, "WORD_REFINER_REVIEW_OWNER": "adapter"}), patch("sys.stdin", io.StringIO(json.dumps(payload))), patch("frontend.adapters.codex.word_refiner.prepare_refinement") as refine, patch("frontend.adapters.codex.word_refiner.request_review") as review, redirect_stdout(output):
            result = word_refiner.main(["capture", "--refine", "--db", str(self.db), "--settings", str(self.settings)])
        self.assertEqual(result, 0)
        self.assertEqual(output.getvalue(), "")
        refine.assert_not_called()
        review.assert_not_called()
        self.assertFalse(self.db.exists())
        self.assertFalse((self.db.parent / "debug").exists())

    def test_background_hook_does_not_overwrite_the_last_user_debug_snapshots(self):
        self.prepare()
        debug = self.db.parent / "debug"
        before = {path.name: path.read_bytes() for path in debug.iterdir()}
        payload = {"hook_event_name": "UserPromptSubmit", "session_id": "thread-one", "turn_id": "background-turn", "cwd": self.cwd, "prompt": "Unapproved subagent input in the parent session."}
        with patch.dict("os.environ", {"WORD_REFINER_DIRECT_ROOT": self.cwd, "WORD_REFINER_REVIEW_OWNER": "adapter"}), patch("sys.stdin", io.StringIO(json.dumps(payload))):
            self.assertEqual(word_refiner.main(["capture", "--refine", "--db", str(self.db), "--settings", str(self.settings)]), 0)
        self.assertEqual({path.name: path.read_bytes() for path in debug.iterdir()}, before)
        self.assertEqual(len(word_refiner.read_messages(self.db)), 1)

    def test_hook_without_adapter_ownership_still_blocks_a_missing_direct_approval(self):
        payload = {"hook_event_name": "UserPromptSubmit", "session_id": "thread-one", "turn_id": "turn", "cwd": self.cwd, "prompt": "Unapproved draft."}
        output = io.StringIO()
        with patch.dict("os.environ", {"WORD_REFINER_DIRECT_ROOT": self.cwd, "WORD_REFINER_REVIEW_OWNER": ""}), patch("sys.stdin", io.StringIO(json.dumps(payload))), redirect_stdout(output):
            self.assertEqual(word_refiner.main(["capture", "--refine", "--db", str(self.db), "--settings", str(self.settings)]), 0)
        self.assertEqual(json.loads(output.getvalue())["decision"], "block")

    def test_legacy_hook_leaves_structured_question_answers_untouched(self):
        answer = {"questionItemId": "question-1", "question": "Which?", "answer": "First"}
        payload = {"hook_event_name": "UserPromptSubmit", "session_id": "thread-one", "turn_id": "turn", "cwd": self.cwd, "prompt": "<send_user_message_question_reply>\n" + json.dumps([answer]) + "\n</send_user_message_question_reply>"}
        with patch.dict("os.environ", {"WORD_REFINER_DIRECT_ROOT": "", "WORD_REFINER_REVIEW_OWNER": ""}), patch("sys.stdin", io.StringIO(json.dumps(payload))), patch("frontend.adapters.codex.word_refiner.request_review") as review:
            self.assertEqual(word_refiner.main(["capture", "--refine", "--db", str(self.db), "--settings", str(self.settings)]), 0)
        review.assert_not_called()
        self.assertFalse(self.db.exists())

    def test_stale_text_offsets_and_multiple_drafts_are_blocked(self):
        rich = copy.deepcopy(self.message)
        rich["params"]["input"][0]["text_elements"] = [{"start": 0, "end": 10}]
        multiple = copy.deepcopy(self.message)
        multiple["params"]["input"].append({"type": "text", "text": "extra"})
        for message in (rich, multiple):
            with self.subTest(message=message), self.assertRaises(direct.SubmissionBlocked):
                self.prepare(message=message)
