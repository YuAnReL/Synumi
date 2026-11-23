# Grouped Settings layout

The Settings window has two top-level tabs and a minimum width of 400 logical pixels. The updated layout keeps both tabs across the top, giving settings rows and long model fields the full content width.

General groups controls under App, Refinement, and Shortcuts. Labels and descriptions sit beside their controls. The shortcut button shows the current combination and accepts a replacement through the existing recorder. Model provider follows the order in which users configure it. Users choose a provider, set up either a ChatGPT connection or API details, enter the model ID, and expand Advanced options when needed. The connection URL, API key, and model ID use full-width fields.

The Settings renderer and its three locale catalogs provide the new structure. Only the content area scrolls. Tabs and the save action stay visible, and saving the active tab preserves its scroll position. Existing profiles load through the same Settings commands and storage formats. The interface language and Windows startup switch save immediately. Wording, translation, shortcut, and provider changes use the save action of their respective tabs.

Validation passed the nine Node bridge and tray tests, the three Rust review gate tests, a locked Windows x64 Cargo check and preview build, and `git diff --check`. The embedded renderer was checked in Windows WebView2 with English, Simplified Chinese, and Traditional Chinese and a 400 × 430 emulated viewport. The isolated profile exercised both connection views, invalid advanced-field focus, and provider saving while scrolled. The check used synthetic local settings. Live account authorization, provider calls, and editor writeback were outside this layout verification.
