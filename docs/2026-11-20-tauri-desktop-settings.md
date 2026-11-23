# Tauri desktop settings

The Electron retirement removed the original Settings window and its runtime controls. The Tauri tray menu now opens a dedicated Settings window with the approved glass style, Model provider and General tabs. Review continues to open as a single compact card. The shortcut help shows the currently configured keys.

Model provider can save the provider, model, options and a Windows-protected API key, or connect a ChatGPT account in the default browser. The account flow preserves PKCE, loopback state and identity checks, scoped usage, refresh and sign-out. A separate capability limits settings commands to the Settings window. The Tauri host sends authorization to the Python refinement worker privately and keeps credentials out of its Review renderer. The desktop settings worker uses Node built-ins and Windows data protection. It does not depend on Electron.

General saves the global shortcut and wording preferences. The host registers a new shortcut before saving it and keeps the previous binding if registration or persistence fails. The startup switch controls the Windows sign-in entry for a standalone Tauri build with its workers beside it. Source and isolated preview launches show startup as unavailable. The earlier Electron startup entry belongs to the past installation.

The first normal run copies an earlier provider file, shortcut, wording preferences and compatible encrypted stores when available. The source files stay in the earlier data directory. Chromium AES-GCM vaults use the earlier DPAPI-protected key for import. New credential writes use Windows current-user protection. The old app remains independently configured. The native backend continues to use Python, and the local settings and authorization worker requires Node.js 22.12 or later. The WSL backend launcher remains outside the Windows Tauri preview.

Validation uses synthetic model settings and simulated browser callbacks. Live ChatGPT sign-in and a Windows sign-out/sign-in cycle require the user's own session.
