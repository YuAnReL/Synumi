# Synumi on macOS

The Windows application bundled the refinement engine and renderer, but its desktop host depended on Win32 for focus, clipboard history, credentials, and login items. macOS now runs the same review gate, renderer, model settings, and model protocol with native platform integrations.

The default Mac shortcut is Command+Option+R. A supported focused draft takes priority. A verified empty input remains quiet. When capture fails, Synumi accepts a clipboard update observed within the preceding 15 seconds, records the version at the shortcut, and checks it again before and after reading. Changes made by Copy suggestion are ignored as draft sources. The preview streams read-only. A validated suggestion can be edited, confirmed on Enter release, or dismissed. Clipboard reviews and readable web selections offer Copy suggestion for manual paste.

The macOS connector uses Accessibility to identify the foreground app, window and input, converts UTF-16 ranges at Rust character boundaries, and validates text and selection again immediately before replacing a native selection. It reads the full resulting value back before reporting success. It rejects password fields, embedded elements, changed drafts and stale focus. WebKit and Chromium can report that their selected-text setters succeeded without editing the page. The connector treats exposed web selections as copy-only and uses the clipboard workflow when an editor exposes no readable draft.

The shared host tracks switches away from the source app, including switches that happen between focus polls on macOS. Mac copy decisions pass the same review ID and eligibility checks before writing to the pasteboard. System settings include the Accessibility prompt and an optional login item. Account tokens and API keys are stored in the Keychain, scoped to a configuration directory. Windows keeps its existing profile and credential format. The macOS bundle uses `com.wordrefiner.synumi` and creates its own profile.

The package targets Apple Silicon and sets macOS 13 as its minimum. Direct download outside the development environment requires a Developer ID signature and notarization. See [the macOS guide](../frontend/ui/tauri/README.macos.md) for build commands and local-provider validation.

## Validation

- On the Apple Silicon Mac mini, the locked host check, 20 macOS host tests, the macOS connector test, 17 refinement tests, and the release build passed. The host tests use synthetic input and a fake account issuer. The 25 renderer and tray tests passed on both platforms.
- On the Mac mini, the packaged app launched with an isolated profile and a loopback provider. The default shortcut registered, the first-launch guide appeared, and launching with `--settings` opened Settings. The ad hoc bundle signature and DMG checksum verified. The app's property list and executable both report macOS 13 as the minimum.
- On Windows x64, the locked check and release build passed. The Windows host test executable passed 24 tests with one live-issuer test ignored. The 6 Windows connector tests and 17 refinement tests passed. The release executable contained the updated renderer assets. An isolated Windows build using the same source displayed all three guide workflows in WebView2 and hid the Mac-only permission controls in Settings.

The new bundle still needs a live editor pass after macOS grants it Accessibility permission. Confirm keyboard-triggered refinement, direct Apply and undo in an AppKit field, and the separate system clipboard permission and copy workflow. The release smoke test used a loopback provider. Live ChatGPT sign-in, persistent Keychain storage, and login item registration remain unverified.
