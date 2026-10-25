import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from backend.paths import PROJECT_ROOT
from backend.storage.messages import read_messages
from frontend.adapters.codex import codex_adapter
from hooks import codex_adapter as legacy_adapter


class CompatibilityTests(unittest.TestCase):
    def test_old_and_new_hook_entry_points_keep_one_shared_history(self):
        with tempfile.TemporaryDirectory() as directory:
            database = Path(directory) / "messages.sqlite3"
            settings = Path(directory) / "settings.json"
            settings.write_text(json.dumps({"interaction_mode": "submit"}), encoding="utf-8")
            entry_points = (
                [str(PROJECT_ROOT / "hooks/word_refiner.py")],
                ["-m", "hooks.word_refiner"],
                [str(PROJECT_ROOT / "frontend/adapters/codex/word_refiner.py")],
                ["-m", "frontend.adapters.codex.word_refiner"],
            )
            for index, entry in enumerate(entry_points):
                payload = {
                    "hook_event_name": "UserPromptSubmit", "session_id": "one-session",
                    "turn_id": f"turn-{index}", "cwd": directory,
                    "prompt": "  Keep `code` and 中文 unchanged.\n",
                }
                result = subprocess.run(
                    [sys.executable, *entry, "capture", "--db", str(database), "--settings", str(settings)],
                    cwd=directory, env={**os.environ, "PYTHONPATH": str(PROJECT_ROOT)},
                    input=json.dumps(payload), capture_output=True, text=True,
                    encoding="utf-8", timeout=10,
                )
                self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))
            messages = read_messages(database)
            self.assertEqual([row["turn_id"] for row in messages], [f"turn-{i}" for i in range(4)])
            self.assertTrue(all(row["prompt"] == payload["prompt"] for row in messages))

    def test_legacy_adapter_preserves_native_command_arguments(self):
        with patch.object(codex_adapter, "load_settings", return_value={"codex_path": "/fake/codex"}), patch.object(codex_adapter.os, "execv", side_effect=RuntimeError("forwarded")) as forward:
            with self.assertRaisesRegex(RuntimeError, "forwarded"):
                legacy_adapter.main(["--version"])
            forward.assert_called_once_with("/fake/codex", ["/fake/codex", "--version"])

    def test_both_adapter_paths_are_rejected_as_the_underlying_runtime(self):
        for runtime in (Path(codex_adapter.__file__), PROJECT_ROOT / "hooks/codex_adapter.py"):
            with self.subTest(runtime=runtime), patch.object(codex_adapter, "load_settings", return_value={"codex_path": str(runtime)}), patch.object(codex_adapter.os, "execv") as forward:
                with self.assertRaisesRegex(RuntimeError, "must not be the Word Refiner adapter"):
                    codex_adapter.main(["--version"])
                forward.assert_not_called()


if __name__ == "__main__":
    unittest.main()
