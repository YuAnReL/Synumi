# macOS Accessibility settings flow

The original button requested a system prompt and immediately read the current permission. The prompt is asynchronous, and the installed build could still match an older permission entry. Both cases could leave the same status on screen after the click.

Settings now offers **Open System Settings** and **Check again**. The first action opens the macOS Accessibility pane and displays feedback when the request starts or fails. The second queries the current process and explains how to update an old entry when macOS still reports a denial. The focus, visibility, and periodic checks continue to refresh the result. Settings reports a grant only when the native Accessibility check returns true.

The renderer and Rust Settings command changed together. The bundle identifier, preferences, and input writeback are compatible with the previous version. The packager accepts a stable signing identity for updates. An ad hoc build has a version-specific code identity, so macOS may require a new grant after replacement. [Apple code-signing requirements](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)

On the Mac mini, an isolated WebKit build opened System Settings in the foreground and reported the real ungranted status again on manual recheck. The locked Mac check, 21 host tests, one connector test, release build, and DMG verification passed. The 28 renderer and tray tests cover opening, rechecking, grant and revocation, and failure feedback. The locked Windows x64 check and release build passed, along with 25 host tests and a WebView2 check of the hidden Mac-only controls. The installed production copy’s new grant remains unverified.
