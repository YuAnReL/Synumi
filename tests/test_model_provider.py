import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from hooks.model_provider import configured_generator, load_settings, RefinementError
from hooks.refinement import INSTRUCTIONS, OUTPUT_SCHEMA


class ModelProviderTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.settings = Path(self.temporary.name) / "settings.json"
        self.settings.write_text(json.dumps({"model": "my-model", "timeout_seconds": 10}))

    def test_codex_request_is_isolated_and_cannot_reenter_the_hook(self):
        def run(command, **kwargs):
            self.assertEqual(command[:2], ["/bundled/codex", "exec"])
            self.assertIn("--ephemeral", command)
            self.assertIn("--ignore-user-config", command)
            self.assertIn("read-only", command)
            self.assertIn("hooks", command)
            self.assertIn("shell_tool", command)
            self.assertIn("my-model", command)
            self.assertEqual(kwargs["timeout"], 10)
            self.assertEqual(json.loads(kwargs["input"]), {"draft": "Can you helps me?"})
            response_file = Path(command[command.index("--output-last-message") + 1])
            response_file.write_text('{"refined_text": "Can you help me?"}')
            return subprocess.CompletedProcess(command, 0)
        with patch("hooks.model_provider.find_codex", return_value="/bundled/codex"), patch("hooks.model_provider.subprocess.run", side_effect=run):
            result = configured_generator(self.settings)(INSTRUCTIONS, "Can you helps me?", OUTPUT_SCHEMA)
        self.assertEqual(result, {"refined_text": "Can you help me?"})

    def test_model_errors_and_timeout_do_not_expose_raw_logs(self):
        for outcome in (subprocess.CompletedProcess([], 1, "secret prompt", "secret token"), subprocess.TimeoutExpired([], 10)):
            with self.subTest(outcome=outcome), patch("hooks.model_provider.find_codex", return_value="/bundled/codex"):
                kwargs = {"side_effect": outcome} if isinstance(outcome, Exception) else {"return_value": outcome}
                with patch("hooks.model_provider.subprocess.run", **kwargs), self.assertRaises(RefinementError) as error:
                    configured_generator(self.settings)(INSTRUCTIONS, "Hello", OUTPUT_SCHEMA)
                self.assertNotIn("secret", str(error.exception))

    def test_bad_settings_are_rejected(self):
        for settings in ([], {"timeout_seconds": True}, {"timeout_seconds": 121}, {"model": None}, {"codex_path": "missing"}):
            with self.subTest(settings=settings):
                self.settings.write_text(json.dumps(settings))
                with self.assertRaises(RefinementError):
                    load_settings(self.settings)


if __name__ == "__main__":
    unittest.main()
