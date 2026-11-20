# Glass Settings, shortcut help, and tray

The approved design extends the Review palette to the existing Model provider and General tabs, shortcut help, and Windows tray menu. The shared frame uses one fine rainbow border and a cool white surface. Within Settings, color is concentrated in the selected tab and Save action. Startup and language use compact switches. Refinement style and shortcut appear together where space allows and stack in a narrow window.

The help card separates the instructions from the current shortcut, which it draws as individual keycaps. Review keeps its full-height kite button and explicit Apply behavior. Existing controls, settings files, credential storage, and review decisions require no migration.

Right-clicking the tray icon on Windows opens the small glass menu. It supports native focus order, arrow keys, Enter, Escape, and dismissal when focus leaves. Electron offers Settings, How to refine, and Quit. Tauri offers How to refine and Quit because its preview configuration still comes from disk and the environment. Electron retains the platform menu outside Windows. Both menu windows can invoke only their named menu actions. A menu window cannot approve, edit, or start a review.

The Electron package and Tauri staging include the shared tray page and script. Electron exposes the tray action through a separate preload. Tauri grants the tray window its own capability and keeps review commands in the Review window.

Validation passed all 52 Electron Node tests and the Windows renderer smoke test with synthetic input. The tests covered provider and general settings, configured shortcut display, the tray action sender check, arrow-key navigation, and Escape dismissal. The Tauri bridge test and the offline check for the Windows MSVC target passed. Windows WebView2 also loaded the staged help and tray pages and exercised their actions with a synthetic bridge. The checks did not launch a linked Tauri executable or write text to a live editor.
