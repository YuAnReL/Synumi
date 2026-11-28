# macOS menu, Accessibility, and login startup

The first macOS release positioned the Windows-style tray popup using coordinates from the status-item click. Synumi now attaches a native menu to its macOS status item so AppKit positions the menu with either mouse button. The native items use the saved interface language and call the existing Settings, Guide, and Quit actions. Windows continues to use its tray popup.

The Accessibility row displays the current process’s permission as granted, needed, or unreadable. Settings checks on opening, on return from System Settings, and periodically while General is visible. The request invokes the system prompt on the AppKit thread. The Mac mini’s system log confirmed a stale code requirement after replacing an ad hoc build. The packager now accepts a signing identity from the current login session. Ad hoc packages can still require the user to replace a previous permission entry.

On the Mac mini, Service Management initially reported `notFound` for a new app, then registered it successfully when asked. Synumi treats that pre-registration status as off on a writable app bundle and attempts registration when enabled. The Settings row shows off, enabled, or waiting for macOS approval, and can open Login Items for approval. An installed app uses the same bundle identifier and existing preferences.

## Validation

- The isolated Mac release build opened Guide and Settings through the native AppKit menu items. WebKit displayed the Accessibility status from the native query. Toggling login startup in Settings registered and unregistered the isolated app in Service Management. The test restored its login item to off.
- The locked Mac check, 21 host tests, one macOS connector test, release build, DMG verification, and 28 renderer and tray tests passed. Renderer tests exercised changes to Accessibility permission, permission check errors, and system approval for login startup. The Mac Development signing identity was inaccessible from SSH, so the tested package uses an ad hoc signature.
- The locked Windows x64 check and release build passed. The Windows host passed 25 tests with one live-issuer test skipped. A Windows WebView2 smoke test checked Guide and Settings, including hidden Mac-only controls.

Physical right-click placement, granting Accessibility to the replacement production app, and an actual macOS logout and login remain manual checks.
