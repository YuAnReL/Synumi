import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from backend.providers import configured_generator, load_settings, RefinementError
from backend.refinement.core import INSTRUCTIONS, OUTPUT_SCHEMA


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
        with patch("backend.providers.codex.find_codex", return_value="/bundled/codex"), patch("backend.providers.codex.subprocess.run", side_effect=run):
            result = configured_generator(self.settings)(INSTRUCTIONS, "Can you helps me?", OUTPUT_SCHEMA)
        self.assertEqual(result, {"refined_text": "Can you help me?"})

    def test_model_errors_and_timeout_do_not_expose_raw_logs(self):
        for outcome in (subprocess.CompletedProcess([], 1, "secret prompt", "secret token"), subprocess.TimeoutExpired([], 10)):
            with self.subTest(outcome=outcome), patch("backend.providers.codex.find_codex", return_value="/bundled/codex"):
                kwargs = {"side_effect": outcome} if isinstance(outcome, Exception) else {"return_value": outcome}
                with patch("backend.providers.codex.subprocess.run", **kwargs), self.assertRaises(RefinementError) as error:
                    configured_generator(self.settings)(INSTRUCTIONS, "Hello", OUTPUT_SCHEMA)
                self.assertNotIn("secret", str(error.exception))

    def test_selected_model_and_lowest_effort_reach_the_isolated_runtime(self):
        self.settings.write_text(json.dumps({"model": "gpt-6-luna", "model_reasoning_effort": "low"}))

        def run(command, **kwargs):
            self.assertEqual(command[command.index("--model") + 1], "gpt-6-luna")
            override = command.index('model_reasoning_effort="low"')
            self.assertEqual(command[override - 1], "-c")
            self.assertIn("--ignore-user-config", command)
            self.assertIn("--ephemeral", command)
            self.assertEqual(kwargs["timeout"], 60)
            response_file = Path(command[command.index("--output-last-message") + 1])
            response_file.write_text('{"refined_text": "Can you help me?"}')
            return subprocess.CompletedProcess(command, 0)

        with patch("backend.providers.codex.find_codex", return_value="/bundled/codex"), \
                patch("backend.providers.codex.subprocess.run", side_effect=run):
            self.assertEqual(configured_generator(self.settings)(INSTRUCTIONS, "Can you helps me?", OUTPUT_SCHEMA),
                             {"refined_text": "Can you help me?"})

    def test_omitting_effort_preserves_the_runtime_default(self):
        with patch("backend.providers.codex.find_codex", return_value="/bundled/codex"), \
                patch("backend.providers.codex.subprocess.run", return_value=subprocess.CompletedProcess([], 1)) as run:
            with self.assertRaises(RefinementError):
                configured_generator(self.settings)(INSTRUCTIONS, "Hello", OUTPUT_SCHEMA)
        self.assertFalse(any(value.startswith("model_reasoning_effort=") for value in run.call_args.args[0]))

    def test_native_windows_model_receives_system_proxy_without_changing_parent_environment(self):
        environment = {"WORD_REFINER_TEST_VALUE": "preserved"}
        proxies = {"http": "http://127.0.0.1:3128", "https": "http://127.0.0.1:3128", "ftp": "http://unused"}

        def run(command, **kwargs):
            self.assertEqual(kwargs["env"], {**environment, "HTTP_PROXY": proxies["http"], "HTTPS_PROXY": proxies["https"]})
            self.assertEqual(dict(os.environ), environment)
            response_file = Path(command[command.index("--output-last-message") + 1])
            response_file.write_text('{"refined_text": "Can you help me?"}')
            return subprocess.CompletedProcess(command, 0)

        with patch.dict(os.environ, environment, clear=True), \
                patch("backend.providers.codex.platform.system", return_value="Windows"), \
                patch("backend.providers.codex.getproxies", return_value=proxies), \
                patch("backend.providers.codex.find_codex", return_value="/bundled/codex"), \
                patch("backend.providers.codex.subprocess.run", side_effect=run):
            result = configured_generator(self.settings)(INSTRUCTIONS, "Can you helps me?", OUTPUT_SCHEMA)
        self.assertEqual(result, {"refined_text": "Can you help me?"})

    def test_explicit_proxy_environment_is_preserved_including_empty_values_and_bypasses(self):
        from backend.providers.codex import model_environment

        for variable, value in (("HTTPS_PROXY", "http://explicit"), ("http_proxy", ""),
                                ("ALL_PROXY", "socks5://explicit"), ("No_Proxy", "localhost")):
            environment = {variable: value}
            with self.subTest(variable=variable), patch.dict(os.environ, environment, clear=True), \
                    patch("backend.providers.codex.platform.system", return_value="Windows"), \
                    patch("backend.providers.codex.getproxies") as system_proxies:
                # Windows normalizes os.environ keys to uppercase itself.
                actual = {key.lower(): item for key, item in model_environment().items()}
                self.assertEqual(actual, {variable.lower(): value})
                system_proxies.assert_not_called()

    def test_other_platforms_and_windows_without_a_static_proxy_keep_their_environment(self):
        from backend.providers.codex import model_environment

        for system in ("Linux", "Darwin", "Windows"):
            environment = {"WORD_REFINER_TEST_VALUE": "preserved"}
            with self.subTest(system=system), patch.dict(os.environ, environment, clear=True), \
                    patch("backend.providers.codex.platform.system", return_value=system), \
                    patch("backend.providers.codex.getproxies", return_value={}) as system_proxies:
                self.assertEqual(model_environment(), environment)
                if system != "Windows":
                    system_proxies.assert_not_called()

    def test_bad_settings_are_rejected(self):
        for settings in ([], {"timeout_seconds": True}, {"timeout_seconds": 121}, {"model": None}, {"codex_path": "missing"},
                         *({"model_reasoning_effort": value} for value in (None, True, [], {}, "", "lowest", " low "))):
            with self.subTest(settings=settings):
                self.settings.write_text(json.dumps(settings))
                with self.assertRaises(RefinementError):
                    load_settings(self.settings)


if __name__ == "__main__":
    unittest.main()
