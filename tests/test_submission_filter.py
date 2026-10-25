import copy
import json
import unittest

from frontend.adapters.codex.submission_filter import should_review, thread_metadata


class SubmissionFilterTests(unittest.TestCase):
    def setUp(self):
        self.thread = {"id": "human", "cwd": "/project", "source": "vscode", "ephemeral": False, "threadSource": "user"}
        self.message = {"id": 1, "method": "turn/start", "params": {"threadId": "human", "turnTrigger": "composer", "input": [{"type": "text", "text": "Can you checks the title summarizer?"}]}}

    def test_composer_text_is_reviewed_regardless_of_its_words_or_output_schema(self):
        self.message["params"]["outputSchema"] = {"type": "object"}
        for text in ("Generate a concise UI title.", "What question does Codex ask?", "You are a helpful assistant.", "Explain <send_user_message_question_reply> to me."):
            self.message["params"]["input"][0]["text"] = text
            self.assertTrue(should_review(self.message, self.thread))
        # Explicit composer metadata also works before thread metadata is known.
        self.assertTrue(should_review(self.message))
        # A task's original purpose does not exclude later human chat drafts.
        for source in ("code_review", "chatgpt_handoff"):
            self.assertTrue(should_review(self.message, {**self.thread, "threadSource": source}))

    def test_background_origins_are_skipped_even_with_composer_like_text(self):
        for metadata in ({"ephemeral": True}, {"source": {"subAgent": "review"}}, {"parentThreadId": "parent"}, {"agentRole": "worker"}, {"source": "exec"}, {"threadSource": "thread_title"}, {"threadSource": "thread_description"}):
            with self.subTest(metadata=metadata):
                self.assertFalse(should_review(self.message, {**self.thread, **metadata}))

    def test_automatic_triggers_in_an_ordinary_conversation_are_skipped(self):
        for trigger in ("thread_title", "thread_description", "send_user_message_async_question", "resume_interrupted_task", "app_tool_create_thread", "unknown_automation"):
            self.message["params"]["turnTrigger"] = trigger
            self.assertFalse(should_review(self.message, self.thread))
        self.message["params"]["turnTrigger"] = "composer_queue_run_now"
        self.assertTrue(should_review(self.message, self.thread))

    def test_missing_trigger_requires_a_known_human_conversation(self):
        self.message["params"].pop("turnTrigger")
        for method in ("turn/start", "turn/steer"):
            self.message["method"] = method
            self.assertTrue(should_review(self.message, self.thread))
            self.assertFalse(should_review(self.message))
            self.assertFalse(should_review(self.message, {**self.thread, "ephemeral": True}))

    def test_question_reply_requires_a_complete_valid_envelope(self):
        answer = {"questionItemId": "q1", "question": "Which?", "answer": "First"}
        for data in (answer, [answer]):
            for prefix in ("", "# Context from my IDE setup:\n\n## My request:\n"):
                self.message["params"]["input"][0]["text"] = prefix + '<send_user_message_question_reply>\n' + json.dumps(data) + '\n</send_user_message_question_reply>'
                self.assertFalse(should_review(self.message, self.thread))
        for content in ("not json", "[]", '{"answer":"First"}'):
            self.message["params"]["input"][0]["text"] = '<send_user_message_question_reply>' + content + '</send_user_message_question_reply>'
            self.assertTrue(should_review(self.message, self.thread))
        self.message["params"]["input"][0]["text"] = 'Explain this: <send_user_message_question_reply>' + json.dumps(answer) + '</send_user_message_question_reply>'
        self.assertTrue(should_review(self.message, self.thread))

    def test_tool_responses_and_inputs_without_prose_are_skipped(self):
        self.message["params"]["toolOutput"] = {"name": "create_thread", "output": "continue"}
        self.assertFalse(should_review(self.message, self.thread))
        self.assertFalse(should_review({"id": 1, "result": {"answers": {}}}, self.thread))
        self.message["params"].pop("toolOutput")
        for inputs in ([], [{"type": "image", "url": "data:image"}], [{"type": "text", "text": " "}]):
            self.message["params"]["input"] = inputs
            self.assertFalse(should_review(self.message, self.thread))

    def test_thread_tracking_preserves_origin_without_retaining_history(self):
        response = {"id": "temporary", "cwd": "/project", "turns": [{"secret": "conversation"}]}
        before = copy.deepcopy(response)
        metadata = thread_metadata(response, {"ephemeral": True, "threadSource": "thread_title"})
        updated = thread_metadata({"id": "temporary", "cwd": "/other"}, previous=metadata)
        self.assertEqual(response, before)
        self.assertNotIn("turns", updated)
        self.assertTrue(updated["ephemeral"])
        self.assertEqual(updated["cwd"], "/other")
        self.assertFalse(should_review(self.message, updated))


if __name__ == "__main__":
    unittest.main()
