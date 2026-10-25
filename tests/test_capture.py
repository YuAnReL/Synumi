import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

from frontend.adapters.codex import word_refiner


SCRIPT = Path(word_refiner.__file__).resolve()


class CaptureTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.database = Path(self.temporary.name) / "data" / "messages.sqlite3"
        self.settings = Path(self.temporary.name) / "settings.json"
        self.settings.write_text(json.dumps({"interaction_mode": "submit"}), encoding="utf-8")
        self.payload = {
            "hook_event_name": "UserPromptSubmit",
            "session_id": "session-one",
            "turn_id": "turn-one",
            "cwd": "/project with spaces",
            "prompt": "  Can you helps me? 帮我修改 😀\n```python\nprint('hello')\n```\n",
        }

    def invoke(self, raw_input, database=None):
        return subprocess.run(
            [sys.executable, str(SCRIPT), "capture", "--db", str(database or self.database), "--settings", str(self.settings)],
            input=raw_input, capture_output=True, text=True, encoding="utf-8", timeout=10,
        )

    def test_hook_preserves_exact_text_and_metadata(self):
        result = self.invoke(json.dumps(self.payload))
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertEqual(result.stderr, "")
        messages = word_refiner.read_messages(self.database)
        self.assertEqual(len(messages), 1)
        for field in ("prompt", "cwd", "session_id", "turn_id"):
            self.assertEqual(messages[0][field], self.payload[field])
        self.assertTrue(messages[0]["captured_at"].endswith("+00:00"))

    def test_repeated_text_is_still_a_separate_submission(self):
        word_refiner.capture_prompt(self.payload, self.database)
        word_refiner.capture_prompt(self.payload, self.database)
        self.assertEqual(len(word_refiner.read_messages(self.database)), 2)

    def test_concurrent_hook_processes_keep_all_submissions(self):
        processes = []
        for index in range(12):
            process = subprocess.Popen(
                [sys.executable, str(SCRIPT), "capture", "--db", str(self.database), "--settings", str(self.settings)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                text=True, encoding="utf-8",
            )
            self.addCleanup(lambda p=process: p.kill() if p.poll() is None else None)
            process.stdin.write(json.dumps({**self.payload, "turn_id": f"turn-{index}"}))
            process.stdin.close()
            process.stdin = None
            processes.append(process)
        for process in processes:
            stdout, stderr = process.communicate(timeout=10)
            self.assertEqual(process.returncode, 0, stderr)
            self.assertEqual(stdout, "", stderr)
        messages = word_refiner.read_messages(self.database)
        self.assertEqual({message["turn_id"] for message in messages}, {f"turn-{i}" for i in range(12)})

    def test_unrelated_events_do_not_create_storage(self):
        result = self.invoke(json.dumps({"hook_event_name": "Stop"}))
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertFalse(self.database.exists())

    def test_invalid_payload_warns_without_blocking_or_leaking_text(self):
        for payload in ("not json", "[]", json.dumps({**self.payload, "turn_id": None})):
            with self.subTest(payload=payload):
                result = self.invoke(payload)
                self.assertEqual(result.returncode, 0)
                output = json.loads(result.stdout)
                self.assertTrue(output["continue"])
                self.assertIn("could not save", output["systemMessage"])
                self.assertNotIn(self.payload["prompt"], result.stdout + result.stderr)
                self.assertFalse(self.database.exists())

    def test_storage_failure_warns_without_blocking(self):
        blocked_parent = Path(self.temporary.name) / "a-file"
        blocked_parent.write_text("not a directory", encoding="utf-8")
        result = self.invoke(json.dumps(self.payload), blocked_parent / "messages.sqlite3")
        self.assertEqual(result.returncode, 0)
        self.assertTrue(json.loads(result.stdout)["continue"])

    def test_database_lock_warns_without_blocking(self):
        word_refiner.capture_prompt(self.payload, self.database)
        connection = sqlite3.connect(self.database)
        self.addCleanup(connection.close)
        connection.execute("BEGIN EXCLUSIVE")
        result = self.invoke(json.dumps(self.payload))
        self.assertEqual(result.returncode, 0)
        self.assertTrue(json.loads(result.stdout)["continue"])

    def test_latest_messages_and_session_filter(self):
        for index, session_id in enumerate(("one", "two", "one", "two")):
            word_refiner.capture_prompt({**self.payload, "session_id": session_id, "prompt": str(index)}, self.database)
        self.assertEqual([message["prompt"] for message in word_refiner.read_messages(self.database, 2)], ["2", "3"])
        self.assertEqual([message["prompt"] for message in word_refiner.read_messages(self.database, 1, "one")], ["2"])

    def test_reading_before_first_submission_does_not_create_storage(self):
        self.assertEqual(word_refiner.read_messages(self.database), [])
        self.assertFalse(self.database.parent.exists())

    def test_generated_hook_runs_from_another_working_directory(self):
        hook = word_refiner.hook_config()["hooks"]["UserPromptSubmit"][0]["hooks"][0]
        # Isolate capture mode and storage from the user's project settings.
        import os
        import shlex
        database_argument = (
            subprocess.list2cmdline([str(self.database)])
            if os.name == "nt" else shlex.quote(str(self.database))
        )
        settings_argument = (
            subprocess.list2cmdline([str(self.settings)])
            if os.name == "nt" else shlex.quote(str(self.settings))
        )
        result = subprocess.run(
            hook["command"] + " --db " + database_argument + " --settings " + settings_argument,
            shell=True, cwd=self.temporary.name, input=json.dumps(self.payload),
            text=True, encoding="utf-8", capture_output=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertEqual(word_refiner.read_messages(self.database)[0]["prompt"], self.payload["prompt"])


if __name__ == "__main__":
    unittest.main()
