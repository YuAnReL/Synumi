# Native Windows LLM connection and system proxy

Date: 2026-10-18

## Problem and evidence

The Electron companion could not obtain a refinement from its native Windows backend. Its saved configuration already selected a working Python interpreter. The packaged Electron backend checker passed, the discovered Codex runtime started successfully, its login status reported ChatGPT authentication, and the required editing flags and feature switches were supported.

One explicitly authorized synthetic refinement timed out after 60.06 seconds. Windows had an enabled static system proxy but no proxy environment variables in the model process. A credential-free connectivity comparison timed out when connecting directly to `chatgpt.com`, while the system-proxy path returned an HTTP response in about 1.4 seconds. This response alone did not establish model access.

The user authorized one further model test using the same saved backend settings and synthetic sentence, with the existing system proxy supplied only to that test process. It succeeded in 13.7 seconds, returned valid refinement JSON, and changed the synthetic sentence. No real composer input, credentials, proxy addresses, or raw runtime logs were printed. These two tests establish the observed effect of supplying the proxy for this installation; they do not establish other accounts or network environments.

## Change

`backend/providers/codex.py` now copies the parent environment for the editing subprocess. On Windows, when none of `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`, or `NO_PROXY` is present, it uses Python's standard-library proxy discovery to supply static system HTTP/HTTPS proxy addresses to that subprocess. Variable detection is case-insensitive, and explicitly empty variables also prevent the fallback. Parent and system environment settings are not modified, and no proxy value is persisted or logged.

Linux, WSL, and macOS retain their existing environment. Model configuration, authentication, isolated temporary working directories, ephemeral/read-only execution, disabled tools/hooks, response validation, and explicit apply-only composer behavior are preserved. There are no added runtime dependencies, protocol changes, or storage migrations.

The [official permissions documentation](https://learn.chatgpt.com/docs/permissions) distinguishes model service traffic from sandboxed command networking. This repair supplies the model subprocess's transport environment without changing sandbox permissions or loading the user's general Codex configuration.

## Validation

Before the change, all 74 Python, 17 Electron Node, and 66 compatibility VS Code Node tests passed. Sixteen provider/refinement/draft tests also passed under the configured native Windows Python. The two authorized live model tests and credential-free network comparison are described above.

Regression coverage exercises actual provider subprocess arguments, child-only system proxy propagation, explicit proxy precedence including empty values and bypass variables, unchanged non-Windows environments, and Windows without a static proxy.

Post-change validation completed:

- `python3 -m unittest discover -s tests -v`: 77 passed.
- `npm --prefix frontend/ui/electron test`: 17 passed.
- `npm --prefix frontend/ui/vscode test`: 66 passed.
- Provider, refinement, and draft-worker tests under the configured native Windows Python: 19 passed. The initial run exposed a test assumption about environment-variable casing; Windows uppercases environment keys, so the precedence assertion now compares their case-insensitive identity and original values.
- The actual native Windows environment helper selected the existing system HTTPS proxy and left the parent environment unchanged, without invoking a model.
- Built `dist/electron-proxy-fix/Word Refiner-win32-x64/Word Refiner.exe` using the cached official Windows Electron ZIP after checksum verification. Packaged backend sources match the repository, and project model settings, user data, tests, and diagnostic harnesses are excluded.
- The new packaged Electron backend checker passed against the saved native Python/model settings with only the diagnostic's backend root changed. Its packaged Python backend completed a synthetic protected-literal refinement using a fake model process, supplied the actual system proxy to that process, and preserved the parent environment.
- `python3 tools/package_extension.py` rebuilt the compatibility VSIX without installation.
- Local documentation links and `git diff --check` passed. No renderer/browser smoke or real composer mutation was performed in this task.

## Limits and deployment

The automatic fallback covers static HTTP/HTTPS proxy settings. It does not translate PAC scripts, proxy auto-discovery, or Windows proxy bypass-list patterns. Supply explicit proxy environment variables for environments requiring those policies; their existing selection remains in control.

`Check backend` remains a local prerequisite check and makes no model request. It cannot confirm network access, authentication validity, quota, or model entitlement. The successful live test exercised the saved native Python backend with the same proxy environment that the repair supplies; the final repository implementation and packaged build have not received an additional live model call. No real Electron-to-Codex composer capture/apply or message submission has been verified in this task.

Existing portable builds contain their own backend copy. A new build must use its own `resources/app` backend folder in Settings, rather than the backend folder saved for an earlier build. Saved user settings are left intact.

To use this build, launch `dist/electron-proxy-fix/Word Refiner-win32-x64/Word Refiner.exe`, open Settings, select the new build's `resources/app` directory as Backend folder, run Check backend, and save. Keep the existing native Python executable and model-settings filename. Quit any previous Word Refiner instance first because the app uses a single-instance lock. The complete shortcut/card/apply flow still needs a user retest.

## Activation after the stale-build report

The user subsequently reported a card remaining on “Refining your draft…”. Read-only process inspection found that the running executable was still from `dist/electron/`, and the saved backend root still selected `dist/electron-backend-fix/`. Neither selected the proxy-repair backend. The new build's source files and local backend prerequisites were verified before changing the active installation.

The user explicitly authorized backing up the companion configuration, selecting the new backend, and restarting Word Refiner. The original configuration bytes were retained in a `companion.before-proxy-fix.2026-10-18.<unique-id>.json` file beside `companion.json`. The update used atomic file replacement and checked for concurrent configuration changes before writing. Only the backend root changed; the runtime, Python executable, model-settings filename, distribution, and shortcut were preserved. Only the verified Word Refiner process tree was terminated, and the proxy-fix executable was started. No composer capture, write, or submission was performed.

The launch wrapper timed out while collecting inherited process output. Independent follow-up probes confirmed the resulting state: the old executable was no longer running, all Word Refiner processes used the new executable, the saved backend root selected the new build, the backup was readable, other settings were preserved, and the packaged backend checker passed using the actual saved configuration. These activation checks initiated no additional model request. The complete shortcut/card/apply flow remains pending a user retest.
