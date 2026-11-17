from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from frontend.adapters.codex import word_refiner


class ReviewFailureTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.database = self.root / "data" / "messages.sqlite3"
        self.endpoint = self.database.parent / "review-server.json"
        self.settings = self.root / "settings.json"
        self.settings.write_text(json.dumps({"interaction_mode": "submit"}), encoding="utf-8")
        self.payload = {
            "hook_event_name": "UserPromptSubmit",
            "session_id": "review-session",
            "turn_id": "review-turn",
            "cwd": str(self.root),
            "prompt": "Can you checks this? 私の文\n  keep spaces  \n",
        }

    def invoke(self, payload=None, database=None):
        return subprocess.run(
            [sys.executable, word_refiner.__file__, "capture", "--review", "--db", str(database or self.database), "--settings", str(self.settings)],
            input=json.dumps(self.payload if payload is None else payload),
            capture_output=True, text=True, encoding="utf-8", timeout=10,
        )

    def assert_blocked(self, result):
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["decision"], "block")
        self.assertEqual(result.stderr, "")
        self.assertNotIn(self.payload["prompt"], result.stdout)

    def test_missing_companion_blocks_and_records_error(self):
        self.assert_blocked(self.invoke())
        message, = word_refiner.read_messages(self.database)
        self.assertEqual(message["review_decision"], "error")
        self.assertEqual(message["prompt"], self.payload["prompt"])
        self.assertIsNotNone(message["reviewed_at"])

    def test_invalid_endpoint_never_connects_or_allows(self):
        self.endpoint.parent.mkdir()
        for descriptor in ({"port": True, "token": "a" * 64}, {"port": 5, "token": "bad\r\n" * 10}, []):
            with self.subTest(descriptor=descriptor):
                self.endpoint.write_text(json.dumps(descriptor), encoding="utf-8")
                self.assert_blocked(self.invoke())

    def test_invalid_payload_or_storage_failure_blocks(self):
        self.assert_blocked(self.invoke([]))
        parent = self.root / "a-file"
        parent.write_text("not a directory", encoding="utf-8")
        self.assert_blocked(self.invoke(database=parent / "messages.sqlite3"))

    def test_old_database_is_upgraded_without_losing_captures(self):
        self.database.parent.mkdir()
        with sqlite3.connect(self.database) as connection:
            connection.execute("CREATE TABLE messages (id INTEGER PRIMARY KEY, captured_at TEXT NOT NULL, session_id TEXT NOT NULL, turn_id TEXT NOT NULL, cwd TEXT NOT NULL, prompt TEXT NOT NULL)")
            connection.execute("INSERT INTO messages VALUES (1, 'earlier', 'old-session', 'old-turn', '/old', 'old prompt')")
        connection.close()
        self.assert_blocked(self.invoke())
        earlier, reviewed = word_refiner.read_messages(self.database)
        self.assertEqual((earlier["prompt"], earlier["review_decision"]), ("old prompt", "captured"))
        self.assertEqual(reviewed["review_decision"], "error")

    def test_another_submissions_response_cannot_approve_this_message(self):
        self.endpoint.parent.mkdir()
        self.endpoint.write_text(json.dumps({"port": 1234, "token": "a" * 64}), encoding="utf-8")
        for response in ({"request_id": "another-message", "decision": "send"}, {"decision": "send"}, []):
            with self.subTest(response=response), patch("frontend.shared.review_client.http.client.HTTPConnection") as client:
                client.return_value.getresponse.return_value.status = 200
                client.return_value.getresponse.return_value.read.return_value = json.dumps(response).encode()
                output = io.StringIO()
                with patch("sys.stdin", io.StringIO(json.dumps(self.payload))), redirect_stdout(output):
                    code = word_refiner.main(["capture", "--review", "--db", str(self.database), "--settings", str(self.settings)])
                self.assertEqual(code, 0)
                self.assertEqual(json.loads(output.getvalue())["decision"], "block")
        self.assertTrue(all(row["review_decision"] == "error" for row in word_refiner.read_messages(self.database)))

    def test_old_companion_blocks_before_contacting_the_model(self):
        self.endpoint.parent.mkdir()
        self.endpoint.write_text(json.dumps({"port": 1234, "token": "a" * 64}), encoding="utf-8")
        output = io.StringIO()
        with patch("backend.providers.configured_generator") as generator, patch("sys.stdin", io.StringIO(json.dumps(self.payload))), redirect_stdout(output):
            code = word_refiner.main(["capture", "--refine", "--db", str(self.database), "--settings", str(self.settings)])
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(output.getvalue())["decision"], "block")
        generator.assert_not_called()


if __name__ == "__main__":
    unittest.main()
