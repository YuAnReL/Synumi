import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from backend.api.model_settings import settings_action
from backend.api.refine_draft import check_backend, prepare_draft
from backend.providers import load_settings, RefinementError


class ModelProviderTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.settings = Path(directory.name) / "settings.json"

    def write(self, settings):
        self.settings.write_text(json.dumps(settings), encoding="utf-8")

    def test_old_provider_requires_an_explicit_save_to_switch(self):
        for provider in ({"provider": "codex"}, {}):
            with self.subTest(provider=provider):
                self.write({**provider, "codex_path": "private-old-path", "model": "old-model",
                            "interaction_mode": "shortcut", "debug": False})
                original = self.settings.read_bytes()
                with patch("backend.providers.openai_chatgpt.build_opener") as opener:
                    self.assertEqual(check_backend(self.settings), {"status": "error", "reason": "model_provider_removed"})
                    self.assertEqual(prepare_draft("Synthetic draft", self.settings)["reason"], "model_provider_removed")
                    opener.assert_not_called()
                editable = settings_action(self.settings, "get", {})
                self.assertTrue(editable["provider_removed"])
                self.assertEqual(editable["settings"], {"provider": "openai_chatgpt", "model": "gpt-6-luna", "model_reasoning_effort": "none"})
                self.assertEqual(self.settings.read_bytes(), original)
                payload = {"revision": editable["revision"], "settings": editable["settings"]}
                with self.assertRaises(RefinementError):
                    settings_action(self.settings, "save", {**payload, "settings": {"provider": "codex"}})
                self.assertEqual(settings_action(self.settings, "validate", payload), {"status": "ok"})
                self.assertEqual(self.settings.read_bytes(), original)
                self.assertNotIn("provider_removed", settings_action(self.settings, "save", payload))
                self.assertEqual(load_settings(self.settings), {**editable["settings"], "interaction_mode": "shortcut", "debug": False})
                self.assertEqual(check_backend(self.settings)["provider"], "openai_chatgpt")
                backups = self.settings.parent.glob("settings.json.before-model-settings.*.json")
                self.assertIn(original, [backup.read_bytes() for backup in backups])

    def test_bad_settings_are_rejected(self):
        for settings in ([], {"timeout_seconds": True}, {"timeout_seconds": 121}, {"model": None},
                         *({"model_reasoning_effort": value} for value in (None, True, [], {}, "", "lowest", " low "))):
            with self.subTest(settings=settings):
                self.write({"provider": "openai_chatgpt", **settings} if isinstance(settings, dict) else settings)
                with self.assertRaises(RefinementError) as error:
                    load_settings(self.settings)
                self.assertEqual(error.exception.reason, "model_settings_invalid")
