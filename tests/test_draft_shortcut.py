import io
import json
from contextlib import redirect_stdout
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from backend.api.refine_draft import prepare_draft, check_backend, main as draft_main
from backend.providers import RefinementError
from frontend.adapters.codex import word_refiner
from frontend.adapters.codex.interaction import interaction_mode


class DraftRefinementTests(unittest.TestCase):
    def test_plain_draft_preserves_whitespace_and_protected_literals(self):
        original = "\ncan you helps me with `x = 1` and /tmp/demo.py? 😀\n"
        def generate(_instructions, masked, _schema):
            return {"refined_text": masked.replace("helps", "help")}
        result = prepare_draft(original, "unused", generator=generate)
        self.assertEqual(result["refined_text"], original.replace("helps", "help"))
        self.assertEqual(result["original_text"], original)

    def test_failed_model_or_corrupted_literals_offer_no_revision(self):
        def failed(*_args):
            raise RefinementError("private model output")
        for generate in (failed, lambda *_args: {"refined_text": "Lost code"}):
            result = prepare_draft("please checks `secret_code`", "unused", generator=generate)
            self.assertEqual(result["status"], "error")
            self.assertNotIn("refined_text", result)
            self.assertNotIn("private model output", result["error"])

    def test_invalid_or_oversized_draft_never_calls_provider(self):
        for text in (None, "  ", "😀" * 32769):
            with self.subTest(text_type=type(text).__name__), patch("backend.api.refine_draft.configured_generator") as provider:
                with self.assertRaises(ValueError):
                    prepare_draft(text, "unused")
                provider.assert_not_called()

    def test_backend_check_validates_local_setup_without_running_model_or_reading_draft(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = root / "settings.json"
            runtime = root / "codex"
            runtime.touch()
            settings.write_text(json.dumps({"provider": "codex", "codex_path": str(runtime)}))
            with patch("backend.providers.codex.subprocess.run") as model:
                self.assertEqual(check_backend(settings), {"status": "ready"})
                output = io.StringIO()
                with patch("sys.stdin", None), redirect_stdout(output):
                    self.assertEqual(draft_main(["--check", "--settings", str(settings)]), 0)
                self.assertEqual(json.loads(output.getvalue()), {"status": "ready"})
                self.assertNotIn(str(runtime), output.getvalue())
                model.assert_not_called()

    def test_backend_check_explains_missing_settings_runtime_and_malformed_settings_safely(self):
        with tempfile.TemporaryDirectory() as directory:
            settings = Path(directory) / "settings.json"
            self.assertEqual(check_backend(settings)["reason"], "model_settings_missing")
            for content in ('{"private secret":', '[]', '{"provider":"unsupported"}'):
                settings.write_text(content)
                result = check_backend(settings)
                self.assertEqual(result, {"status": "error", "reason": "model_settings_invalid"})
                self.assertNotIn("private", json.dumps(result))
            settings.write_text('{}')
            with patch("backend.providers.codex.find_codex", side_effect=RefinementError("secret log", reason="model_runtime_unavailable")):
                self.assertEqual(check_backend(settings)["reason"], "model_runtime_unavailable")

    def test_worker_keeps_safe_model_failure_reasons_without_private_logs(self):
        for reason in ("model_timeout", "private log"):
            def fail(*_args):
                raise RefinementError("secret model output", reason=reason)
            result = prepare_draft("hello", "unused", generator=fail)
            self.assertEqual(result["reason"], reason if reason == "model_timeout" else "model_request_failed")
            self.assertNotIn("secret model output", json.dumps(result))

    def test_shortcut_mode_bypasses_registered_review_without_capture(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            settings = root / "settings.json"
            settings.write_text(json.dumps({"interaction_mode": "shortcut"}), encoding="utf-8")
            payload = {"hook_event_name": "UserPromptSubmit", "prompt": "ordinary native send"}
            stdout = io.StringIO()
            with patch("sys.stdin", io.StringIO(json.dumps(payload))), redirect_stdout(stdout), patch.object(word_refiner, "capture_prompt") as capture:
                result = word_refiner.main(["capture", "--review", "--refine", "--settings", str(settings), "--db", str(root / "unused.sqlite3")])
            self.assertEqual(result, 0)
            self.assertEqual(stdout.getvalue(), "")
            capture.assert_not_called()
            self.assertFalse((root / "unused.sqlite3").exists())
            settings.write_text('{}', encoding="utf-8")
            self.assertEqual(interaction_mode(settings), "submit")
            settings.write_text('{"interaction_mode":"unknown"}', encoding="utf-8")
            with self.assertRaises(ValueError):
                interaction_mode(settings)


if __name__ == "__main__":
    unittest.main()
