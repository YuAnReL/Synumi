# ChatGPT account model picker

Settings accepted a manually entered ChatGPT model ID. A typo or an ID outside the connected account’s model catalog surfaced only when the user tried to refine a draft.

On Windows and macOS, **Settings → Model provider** loads available models for the active ChatGPT connection once plan usage has been authorized. Signing in or switching connections reloads the list. **Refresh models** retries a failed request or checks for changes. The saved model remains selected if the active account offers it. If unavailable, Settings asks the user to choose from the list and preserves the previous on-disk settings until the user saves a selection.

The Rust host shares one catalog reader across Settings, Save provider, and refinement. It preserves service order, filters to list-visible model IDs, and removes duplicates. The Settings action returns only model IDs to the renderer. Saving checks the selected ID against the active connection again, and the existing provider settings format still stores the ID as a string. Existing profiles and model settings require no migration.

API provider settings accept model IDs supplied by the user. Claude is available through its API integration. Anthropic directs third-party products to use API authentication. [Claude Code authentication and credential use](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use)

## Validation

- The renderer bridge and tray suite passed 26 tests. It covers account authorization, catalog retries, model selection, account switching, and sign-out using synthetic settings responses.
- The locked Windows x64 Cargo check and release build passed with the existing WSL cross-build toolchain. The compiled host test suite ran on Windows with 25 passing tests. The optional public issuer probe was skipped.
- The refinement backend passed 17 tests on Windows.
- Windows WebView2 opened the embedded Settings page from the release build with an isolated configuration. The check exercised the disconnected host response, the dropdown with simulated connected accounts, the refresh button layout, all three interface languages, and the API model input.

Native UI validation covered Windows. Account authorization and model requests were tested with synthetic responses and loopback services.
