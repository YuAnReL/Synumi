# Workflow Agent input capabilities

The Dashboard Agent could reject screenshot workflows because it received a list of readable entries and a list of model modalities, but no inventory of interactive controls. Its instructions also favored scripted Input for new workflows. A generated form could still default to matching external sources and never show the capture button.

## Authoring and launch

The workflow engine now uses the same method table to validate custom fields, build standard forms and describe input controls to the Agent. The authoring request includes entry kinds, form methods and their data fields, the current form's restrictions and the selected model's capabilities. These are retained when a large draft is reduced to an index.

The Agent uses version 6 for interactive text and media, version 5 for scripted matching and version 8 for parsed documents. An image field can permit a user-initiated screenshot, paste or file selection. An existing clipboard image can be matched without opening the selector. Capture and recording stay under user control. An LLM receiving an image still requires image support. The screenshot example supplies a default question when the optional text is absent so both inputs declared by its LLM are present.

The editor supplies the launch condition and whether the user has chosen it. A draft or patch can return an optional `suggested_launch_condition` in its arguments. The host defaults new interactive workflows to opening a form. Existing saved settings and manual choices take precedence. Imported interactive drafts also start in form mode. The Dashboard lists each custom field's methods and flags an interactive draft configured for matching.

Agent trials of scripted Input now use the selected launch path for samples and empty-input checks. Form submissions use the host's normal form contract. Matching uses simulated entries. Report replay keeps the original acquired data. A change to the suggested launch path invalidates the current trial. The local launch condition is recorded in Agent trial reports.

## Compatibility

No migration or new graph version is required. Existing version 7 raw-file workflows retain support. Older requests can omit the new launch metadata. Local settings stay outside exported packages. An existing workflow set to match still needs a manual change to open a form. The repository workflow skill and the three README editions describe the updated choices.

## Verification

- The renderer build and 79 frontend tests passed. The backend passed 75 tests, including the screenshot example with a question, without a question and without the required image.
- Locked Tauri checks and tests passed on Windows and Apple Silicon macOS. Windows passed 59 tests and skipped the optional public metadata probe. macOS passed 52 tests and 8 Python packaging tests.
- An isolated Windows release build used WebView2, synthetic settings and a loopback provider. It imported the example package and exercised two Agent calls, the missing-sample response, the form default, the displayed controls and the manual launch hint. A macOS WKWebView check used a simulated bridge to verify the editor controls and hint.
- The standard Windows release ZIP was extracted and its executable compared with the release build. The standard instance was already running, so the Windows UI check used a separate application identifier. No live model or native screen capture was exercised in this change. The tests verify what the Agent receives and how the host handles its responses. Model-specific decisions still require live evaluation.
