#!/usr/bin/env python3
"""Measure Codex prompt-hook behavior using a fake loopback model receiver."""

import argparse
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


HOOK_SOURCE = '''import json, pathlib, sys, time
payload = json.load(sys.stdin)
case = sys.argv[1]
pathlib.Path(sys.argv[2]).write_text(json.dumps({
    "event": payload.get("hook_event_name"), "keys": sorted(payload)
}))
if case == "deny":
    print(json.dumps({"decision": "block", "reason": "Synthetic approval required"}))
elif case == "service_error_denied":
    try:
        raise ConnectionError("Synthetic unavailable service")
    except ConnectionError:
        print(json.dumps({"decision": "block", "reason": "Synthetic service unavailable"}))
elif case == "crash":
    raise SystemExit(1)
elif case == "timeout":
    time.sleep(3)
elif case == "invalid_decision":
    print(json.dumps({"decision": "not_a_supported_decision"}))
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runtime", help="Path to the bundled or installed Codex runtime.")
    args = parser.parse_args()
    if os.name == "nt":
        parser.error("Run this POSIX hook-command experiment from WSL/Linux/macOS.")
    runtime = args.runtime
    if not runtime:
        settings = Path(__file__).resolve().parents[1] / "word-refiner-settings.json"
        if settings.exists():
            runtime = json.loads(settings.read_text(encoding="utf-8")).get("codex_path")
        runtime = runtime or shutil.which("codex")
    if not runtime or not Path(runtime).is_file():
        parser.error("Provide --runtime or configure a bundled Codex runtime.")
    version = subprocess.run([runtime, "--version"], capture_output=True, text=True, timeout=5)
    cases = ("allow", "deny", "service_error_denied", "crash", "timeout", "invalid_decision")
    observations = []
    requests = []

    class Receiver(BaseHTTPRequestHandler):
        def log_message(self, *arguments):
            pass

        def do_POST(self):
            # The request contains only synthetic data. Never log its body or headers.
            length = int(self.headers.get("Content-Length", "0"))
            if length > 1024 * 1024:
                self.send_error(413)
                return
            self.rfile.read(length)
            requests.append(self.path)
            body = b'{"error":{"message":"Synthetic receiver; no model connected","type":"invalid_request_error"}}'
            self.send_response(400)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Receiver)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="word-refiner-prompt-gate-") as directory:
            root = Path(directory)
            hook = root / "hook.py"
            hook.write_text(HOOK_SOURCE, encoding="utf-8")
            for case in cases:
                marker = root / (case + ".json")
                command = " ".join(shlex.quote(part) for part in (
                    sys.executable, str(hook), case, str(marker),
                ))
                config = [
                    'model="probe-model"', 'model_provider="probe"', 'features.hooks=true',
                    'model_providers.probe.name="Synthetic local receiver"',
                    f'model_providers.probe.base_url="http://127.0.0.1:{server.server_port}/v1"',
                    'model_providers.probe.wire_api="responses"',
                    'model_providers.probe.env_key="WORD_REFINER_SYNTHETIC_API_KEY"',
                    'model_providers.probe.requires_openai_auth=false',
                    'model_providers.probe.request_max_retries=0',
                    'model_providers.probe.stream_max_retries=0',
                    'model_providers.probe.supports_websockets=false',
                    'otel.exporter="none"',
                    'hooks.UserPromptSubmit=[{hooks=[{type="command",timeout=1,command='
                    + json.dumps(command) + '}]}]',
                ]
                arguments = [runtime, "exec", "--ignore-user-config", "--ephemeral",
                             "--skip-git-repo-check", "--dangerously-bypass-hook-trust", "--json"]
                for value in config:
                    arguments.extend(("-c", value))
                arguments.append("Word Refiner synthetic submission-gate test.")
                before = len(requests)
                try:
                    result = subprocess.run(
                        arguments, cwd=root,
                        env={**os.environ, "WORD_REFINER_SYNTHETIC_API_KEY": "synthetic-not-a-real-key"},
                        capture_output=True, text=True, timeout=12,
                    )
                except subprocess.TimeoutExpired:
                    observations.append({"case": case, "status": "runtime_timeout",
                                         "local_provider_requests": len(requests) - before})
                    continue
                events = []
                for line in result.stdout.splitlines():
                    try:
                        events.append(json.loads(line).get("type"))
                    except (ValueError, AttributeError):
                        continue
                observations.append({
                    "case": case, "exit_code": result.returncode,
                    "local_provider_requests": len(requests) - before,
                    "hook_observation": json.loads(marker.read_text()) if marker.exists() else None,
                    "event_types": events,
                })
                # Emit only derived metadata so longer runs still provide progress.
                print(json.dumps(observations[-1]), flush=True)
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2)

    by_case = {entry["case"]: entry for entry in observations}
    baseline = by_case.get("allow", {})
    denominator_valid = (baseline.get("local_provider_requests", 0) > 0 and
                         all(entry.get("hook_observation", {}).get("event") == "UserPromptSubmit"
                             for entry in observations if entry.get("hook_observation") is not None) and
                         all(entry.get("hook_observation") is not None for entry in observations))
    denial_works = all(by_case.get(case, {}).get("local_provider_requests") == 0
                       for case in ("deny", "service_error_denied"))
    summary = {
        "runtime_version": version.stdout.strip(),
        "baseline_and_hook_invocation_verified": denominator_valid,
        "explicit_denial_blocks_local_provider": denominator_valid and denial_works,
        "failure_cases_reaching_local_provider": [entry["case"] for entry in observations
            if entry["case"] in ("crash", "timeout", "invalid_decision")
            and entry.get("local_provider_requests", 0) > 0],
        "real_model_connected": False,
        "interactive_codex_ui_tested": False,
    }
    print(json.dumps(summary, indent=2))
    return 0 if denominator_valid and denial_works else 1


if __name__ == "__main__":
    raise SystemExit(main())
