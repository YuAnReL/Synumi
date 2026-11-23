# Unified Windows input and writeback

The Windows desktop app uses `frontend/platforms/windows/focused-input.ps1` for every supported application, including Codex in VS Code when its focused input meets the same requirements. The former `composer.ps1` profile duplicated draft capture, verification, and writeback. Removing its routing and package entry keeps the desktop path independent of the Codex panel's accessibility layout.

The connector accepts a focused field with verifiable plain text and a supported write interface. It selects UI Automation `SetValue` first when available. Recognized native edit controls and compatible legacy accessibility controls can use their existing write interfaces. Windows focus, control identity, the original draft, and a local snapshot of the field context are checked before the approved replacement is written. The connector reads back the result and attempts to return focus when the foreground still belongs to the review or original app. Sending remains a separate action in the original application.

Read-only and password fields, embedded objects in the text, and fields that cannot be verified are skipped. The unified connector observes generic field context. Its ability to distinguish a conversation change or transient UI updates depends on what the application exposes through Windows accessibility. A stale or unsupported snapshot requires a new capture. No stored data or settings migration is required.

## Validation

- All 40 Python tests, 10 Node tests for the Tauri bridge, tray and Windows connector, and three Rust review-gate tests passed. The new Windows test verifies that a snapshot from the removed profile is rejected for both verification and apply.
- The offline locked Cargo check passed for `x86_64-pc-windows-msvc` using the existing WSL toolchain. A Windows packaging check reused an existing x64 executable. The package loaded its embedded Python worker and contained the unified connector with bytes matching the source.
- An isolated WinForms text box captured successfully, then both the baseline (`5e948d2`) and unified connector declined to resolve its recorded input path during verification. The WPF fixture did not acquire verified foreground focus. Live writeback in VS Code Codex remains unverified.
