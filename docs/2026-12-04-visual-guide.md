# Visual setup and shortcut guide

The two-page guide crowded the instructions and left new users without an example to follow. The guide now uses a 900 × 780 logical-pixel window with a visual above the instructions on each page. The host fits the window to the monitor work area. The content scrolls on smaller viewports while the page controls stay visible.

Setup opens with a still from the Settings interface. **Play demo** shows the sequence from choosing an API provider through entering the connection fields, saving, enabling language conversion, and saving the target language. **Stop demo** restores the still. Leaving the page or closing the guide stops playback. Under the example, the instructions cover ChatGPT accounts, API providers, refinement and translation. The macOS setup page also includes the Accessibility path.

The shortcut page puts a sample draft alongside its suggested revision, with the configured keys between them and an Enter key cue to apply the example. The instructions for input at the caret, selected text, and copied text follow below the example. Page navigation continues to move focus to the current heading.

The recording uses 736 × 320 captures of the actual Settings renderer with a simulated host bridge, a sample endpoint, and a synthetic API key. The English, Simplified Chinese, and Traditional Chinese clips use light-theme Settings. Each locale has a WebP still and a GIF. Tauri embeds these assets through the existing local image policy. Existing profiles reopen the new guide from **How to refine**, using the current first-run marker and preferences.

## Validation

- The 29 renderer and tray tests and four Rust review gate tests passed. The locked Windows x64 Cargo check and isolated release build completed through the WSL toolchain.
- The embedded guide in Windows WebView2 loaded the correct still and played the animation in all three interface languages. The check covered the light and dark guide themes, Play and Stop, switching pages, narrow-window scrolling, and the sample shortcut. Both Simplified Chinese pages were captured and visually inspected at 900 × 780.
- The Windows first-launch test passed, including the first-run marker and reopening the guide in a running instance. Native macOS playback and layout still need a device check.
