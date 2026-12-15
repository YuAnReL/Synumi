# Compact workflow input window

## Why

The fixed 510 × 475 form gave text-only workflows a large empty window and spread file selection, capture and reviewing attachments across several field groups. The approved prototype puts the draft and the materials for one run together in a smaller window.

## Interaction

The shared Tauri form is 644 logical pixels wide before scaling to the monitor. It shows only the controls a workflow declares. The text area grows to five lines before scrolling. Screenshot and recording controls sit at the left of the toolbar. The workflow name opens the field descriptions, file limits, replacement controls and parsing details. A partial or unavailable parse also has a warning outside the disclosure. The kite runs the workflow. Ctrl+Enter and ⌘+Enter use the same submission checks, and Escape cancels. Keyboard shortcuts ignore input method composition.

When any field accepts files, dragging onto the window expands the 35-pixel grid upward to 134 pixels. After a successful drop the grid shows a 98-pixel row of type icons or screenshot thumbnails with filenames underneath. Click the grid or the plus sign to use the single-file system picker. A file can be removed with its own button or with Delete while that button is focused. Recording again replaces the previous microphone take. A new capture or recording preserves separately uploaded files.

## Components and constraints

- The renderer uses the existing input-form HTML, CSS and JavaScript assets, localized messages, and the shared recorder with an optional compact label and icon. The early comparison page keeps a copy of the old renderer and stylesheet so it can still show the previous layout.
- The renderer observes the form border box, including the space reserved for the animated shelf. The Rust host bounds the resulting window size, accounts for display scaling and keeps its bottom edge in place within the work area. Hidden views and reduced-motion settings skip the shelf transition.
- The host form and its workspace module retain the actual paths from native drag events. A single-use random token expires after five seconds and is scoped to the current session. A native drop can originate in another foreground app. The picker, microphone, screenshot, removal and submission keep their existing foreground checks. No filesystem capability or CSP change is needed.
- Files are routed among the declared file methods using extensions, then checked by the existing readers. The host stages a whole batch before installing it. A failure leaves earlier selections unchanged. Host-owned attachment IDs identify individual removals and replacements. Uploaded contents stay scoped to the form and submitted data still passes through the workflow Input contract.
- The staging limit is eight attachments per form. Existing workflows accept one value per input field and image and video share a field. Both the renderer and the host prevent submission while multiple attachments target the same field. File and media format limits are unchanged. Existing settings, workflow definitions, packages and saved runs need no migration.

## Validation

- Built the renderer with `pnpm --dir frontend build`. All 68 renderer tests passed on Windows using pnpm and on macOS using the equivalent Node test command. Coverage includes cancellation, failed drops, duplicate inputs, required fields, parsing warnings, composition and attachment removal.
- Ran the locked Tauri host tests and Cargo check on Windows and Apple Silicon macOS. Windows passed 52 tests with one optional public metadata probe ignored. macOS passed 46. The Windows debug build also passed.
- Checked the actual renderer in headless Edge with synthetic bridge data. Covered the three shelf sizes, light and dark themes, all three locales, long filenames, multi-line text, details, text-only and capture-only layouts, conflict handling and keyboard submission.
- Isolated Tauri debug harnesses loaded the embedded renderer using synthetic fields, a local text document and injected native drag events. WebView2 kept the same bottom edge and text focus through expansion, drop, details and removal. WKWebView on the locked Mac reported the expected sizes, displayed the attachment in the DOM and rejected removal without foreground focus. No live model was contacted.

The harnesses do not establish end-to-end Explorer or Finder dragging, foreground animation and removal on an unlocked Mac, physical microphone or screen recording permission flows, live editor behavior or release packaging.
