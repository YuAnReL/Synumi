# Looping setup recordings

The setup page now starts its API demonstration automatically and loops it while the page is open. The dedicated playback row has been removed. The English, Simplified Chinese, and Traditional Chinese recordings follow the guide's interface language. A system preference for reduced motion selects the matching still. Navigating away from setup or dismissing the guide unloads the media.

The purple box around the successful connection message came from an outline the authoring fixture added to point out the status. The three recordings were captured again with that outline cleared before the success shot. The status now uses the Settings renderer's ordinary text treatment. The pointer and camera sequence still lead the viewer through choosing a provider, filling the connection fields, and saving.

The recordings use the existing bundled image paths and sample Settings data. They retain the same aspect ratio and use the existing configuration and launch profile.

## Validation

- The 30 renderer and tray tests and four Rust review gate tests passed. The locked Windows x64 check and release build also passed.
- All three embedded recordings autoplayed in Windows WebView2. The Simplified Chinese demo returned to the opening shot after a full cycle. The checks also covered reduced-motion stills, unloading on page navigation, and the narrow layout.
- The Windows first-launch and debug launch checks passed. The recording fixture verified the saved status outline was cleared before capture, and the three recaptured success shots were inspected.
- Native macOS playback still needs a device check.
