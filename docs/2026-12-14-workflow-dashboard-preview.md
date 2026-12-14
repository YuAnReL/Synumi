# Workflow Dashboard preview

The workflow editor used one **Freeze workflow** action for changes to a saved workflow's settings and for publishing new workflow definitions. Closing or switching away could also discard draft edits without warning. The preview makes the effect of the main action visible from the workflow sidebar.

## What users see

- **Launch** groups the launch condition, the workflow's required and optional inputs, and its optional direct shortcut. The description follows the selected mode and explains when to provide the input.
- **Save settings** applies edits to the published workflow's settings. **Publish to list** makes the first draft available to run, and **Publish update** replaces the version used by the launcher.
- The sidebar footer shows the save or publish state, including when a draft is pending and the list still uses the published version. Built-in workflows identify their read-only definitions next to the workflow name.
- Closing the editor or the Dashboard, switching workflows, and importing over an opened draft prompt for a decision when there are unsaved changes. The dialog offers keeping the editor open, discarding changes, or using the same save or publish action as the sidebar.

## Implementation and compatibility

The shared renderer compares the open workflow's definition and settings with the last saved values. A parameter's schema contributes to the definition, and its selected value contributes to the settings. All save and publish actions use the existing freeze command. The desktop host routes the Dashboard's native close request through the renderer's confirmation. The storage and portable workflow formats require no migration. The existing launcher and input-form rules continue to govern runtime availability and validation.

The Windows x64 preview uses a separate Tauri application identifier. Its included launcher opens the Dashboard with a dedicated local settings directory.

## Validation

- All 49 frontend tests and the graph asset build passed.
- The locked Tauri checks passed on Windows and macOS. The host test results were 43 passed and one ignored on Windows, and 37 passed on macOS.
- The Windows x64 ZIP was extracted and its WebView2 Dashboard opened with an isolated profile. The check covered the launch sidebar, discarding changes, native window-close confirmation, saving the launch condition, and publishing an imported workflow without contacting a model.
- An isolated macOS WKWebView displayed the built-in settings sidebar and restored the composer when opening a custom workflow.
