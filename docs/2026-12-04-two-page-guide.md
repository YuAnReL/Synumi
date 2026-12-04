# Two-page desktop guide

The original guide started with the shortcut and assumed that a working model provider was already configured. New users also needed to know where to choose English refinement or translation before trying that shortcut.

The guide now opens on setup. It shows where to find Settings and how to connect a ChatGPT account or enter an API key, model ID, and Base URL when required. It explains the language conversion switch, target language, and save action. On macOS, the setup page also points to the Accessibility controls. Settings explains that the same shortcut runs the saved mode.

**Next** opens the shortcut page with the current key combination and the existing cursor, selection, and clipboard instructions. **Back** returns to setup. **Got it** closes the guide from the shortcut page. **Esc** and the close button work on both pages. After navigation, keyboard focus moves to the new heading.

The shared Tauri renderer holds the current page in the open window. The host uses a 704 × 352 logical-pixel window to fit the setup instructions, and the guide content can scroll when space is limited. Existing preferences and the welcome marker continue to work without migration. Users who have already seen the guide can reopen it from **How to refine** or with `--debug-guide`.

## Validation

- The 29 renderer and tray tests and four Rust review gate tests passed. The locked Windows x64 Cargo check and isolated release build completed through the WSL toolchain.
- The embedded renderer in Windows WebView2 displayed both pages in English, Simplified Chinese, and Traditional Chinese. The check covered the light and dark themes, Enter on Next, Back, narrow-window scrolling, and the new mode description in Settings.
- The existing Windows first-launch test passed in the Windows session. It exercised the first-run marker, debug launch, and reopening the guide in a running instance.
- Renderer tests cover the macOS shortcut labels and the Accessibility note. Native macOS layout and system permissions still need a device check.
