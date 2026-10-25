# Native Windows Python setup with uv

The Windows companion's native backend could not start because its `python` command resolved to the Microsoft Store execution alias. The user authorized installing Python with uv. This setup uses a native Windows interpreter, keeping the companion and editing backend on the input machine.

## Installation and configuration

uv was not installed on Windows. The official Windows x64 release archive for uv 0.13.0 was downloaded from Astral's GitHub release and verified against its published SHA-256 digest. Its executables were extracted into a versioned directory under `%LOCALAPPDATA%\Word Refiner\tools\`.

uv installed CPython 3.12.15 with these options:

```powershell
uv python install 3.12 --no-bin --no-registry --no-config
uv python find 3.12 --managed-python --no-python-downloads --offline --no-config
```

The [uv Python installation reference](https://docs.astral.sh/uv/reference/cli/#uv-python-install) documents these flags. The installation does not change PATH, install launcher executables into a bin directory, or register Python in the Windows registry. Word Refiner launches the interpreter directly by its absolute path; uv is used for installation rather than every refinement.

The companion configuration selects the native runtime, the returned interpreter, and the current portable build's backend folder. Its existing native model-settings file and shortcut are preserved. The previous companion configuration is backed up beside it. Updating the file uses atomic replacement and refuses to overwrite settings changed since the prerequisite check.

## Validation

- The installed interpreter reports Python 3.12.15 and native Windows execution.
- The packaged Electron backend client passes the native prerequisite check with this interpreter and the existing model settings.
- Sixteen existing provider, refinement, and draft-worker tests pass under the installed Windows Python. Providers are simulated; protected content, model failures, isolated requests, backend checks, and shortcut bypass behavior are covered.

No runtime source changes or new package build were needed. The Electron README now includes uv installation instructions. Model credentials and Codex settings were not modified, and no live model request or real composer write was made.

The running companion was left running. Quit it from its tray menu and launch `dist/electron-backend-fix/Word Refiner-win32-x64/Word Refiner.exe` to load the saved native configuration. A shortcut retest is still needed to verify model sign-in, access, and the complete review flow.
