# File types in the workflow input window

## Problem

The form already used each workflow field's methods to show text, screenshot and recording controls. Its grid still advertised generic file selection, and a picker or drop could route an undeclared image or audio file through a legacy raw-file field. A workflow allowing microphone capture also needs to be able to decline prerecorded files.

## Behavior and implementation

The renderer lists only file-enabled input types on the grid, in the expanded target and on the add button. Text entry, direct image paste, screenshots and microphone capture continue to use their separate methods. A form without file methods has no upload action. A capture can still appear in the attachment row.

The host derives allowed kinds from the current session, narrowing the list for a specific field. Windows uses an Explorer filter and macOS uses NSOpenPanel content types for the common extensions of those kinds. The generic legacy file picker remains unrestricted visually because it accepts arbitrary non-media formats. Dashboard acquisition, fixed bindings and workflow definitions are unchanged.

Drag feedback uses extensions without opening files. After selection or drop the host checks the whole batch and validates each input. A recognized media extension needs its corresponding file method. Image, audio and video readers still check the actual media type. For document and raw-file fields the backend checks the same bounded snapshot that is parsed or staged, including signatures of supported media and other common containers. This catches renamed files without adding a second read. Failed batches and replacement attempts preserve previous inputs. No paths or file contents are sent to the renderer for filtering.

## Compatibility and limits

There is no migration. Existing form scripts still receive their declared input types. A version 7 workflow accepting raw files now needs the appropriate media field with file input enabled to accept recognized media in the form. Common document extensions are listed in the native dialogs. UTF-8 documents with other non-media extensions can still be dropped. Extension and signature checks do not identify every possible binary format.

## Validation

- Built the renderer and ran all 71 frontend tests on Windows and macOS. Tests cover file-only media, capture-only methods alongside document uploads, declined drops and preservation of existing attachments.
- Backend suites passed on Windows and macOS, including renamed media and ordinary binary input. Both locked Tauri host test suites and checks passed, as did the macOS connector tests and Windows debug build.
- In Edge, checked text-only, document, audio, mixed and capture-only controls and the rejected drag state. Isolated WebView2 and WKWebView harnesses injected native drops. A batch including an MP3 and another containing a GIF disguised as text both left the previous three documents intact. WebView2 submitted those three documents to a local test script. The first Windows launch showed a transient viewport size mismatch and the repeat launch had matching sizes.
- macOS was locked, so foreground submission was unavailable. The system dialogs and physical Explorer and Finder dragging were not exercised manually. No live model or editor was used.
