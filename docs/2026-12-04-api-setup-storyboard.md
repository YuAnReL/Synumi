# API setup recording

The original setup recording used a shallow Settings viewport, so the provider form and translation controls appeared crowded and the viewer had to infer where to look between each shot. The revised recording uses a full 920 × 600 Settings viewport as its source and gives the API setup one complete sequence.

1. Establish the full Settings window before the pointer opens **Model provider**.
2. Follow the pointer into the provider menu. Select **OpenAI compatible**, then zoom in on the Base URL, API key, and model ID in order.
3. Focus **Save and test connection**, show the connection result, and return to the full window. The final frame remains visible after a single play. **Back to preview** returns to the cover.

The Settings renderer supplies the interface and localized labels. The recording uses a simulated host bridge, a sample endpoint, and a synthetic masked API key. The camera moves and click indicator were composited over those captures. All three interface languages use the same sequence. The 864 × 420 cover and 720 × 350 recording share one aspect ratio, so playback starts without a layout shift. The guide window is 900 × 810 logical pixels and uses the existing monitor fit and scrolling behavior.

The media replaces the existing bundled assets under the current local image policy. The written setup instructions continue to cover the ChatGPT account and translation settings. Existing profiles use their current welcome marker and Guide entry point.

## Validation

- The 30 renderer and tray tests and four Rust review gate tests passed. The Windows x64 Cargo check and isolated build passed with the locked dependencies.
- In the embedded Windows WebView2, all three localized recordings loaded, advanced, and replayed from the opening view. The Simplified Chinese recording held the final result after the animation ended. The guide also passed navigation, narrow viewport, and first-launch checks.
- Native macOS playback and layout still need a device check.
