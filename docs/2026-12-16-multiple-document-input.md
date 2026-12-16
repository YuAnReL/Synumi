# Multiple documents in one form submission

## Problem

The compact input window could stage several documents but marked them as conflicting. The host previously assigned the same document field repeatedly, so simply removing the UI check would have lost all but the last document. A useful batch must preserve the order, content, status and warnings of every selection.

## Behavior

- In a workflow that accepts document input, drop several supported documents, choose multiple files from the grid or add more with the plus button. The eight-attachment limit still covers the entire form. File size and parser limits apply to each document. The Input script keeps its existing time and memory limits.
- Documents have distinct attachment IDs. Removing one preserves the others. The details view shows separate summaries and partial parsing warnings include the affected filename. A batch that fails parsing leaves the existing selection unchanged.
- The host and renderer still allow one audio input and one shared image or video input at submission. An extra recording or video requires resolving the conflict. Legacy version 7 raw file workflows remain single-file.
- Windows uses the Explorer multi-select dialog and macOS uses the URLs returned by NSOpenPanel. The Dashboard, fixed bindings and explicit replacement operations keep single selection. Paths stay in the native host during form acquisition.

## Input and compatibility

The version 8 Input contract retains the document modality. A single selection or fixed binding yields the original object. With multiple selections, `result.data.document` is a frozen array in the order displayed. Each item retains its own format, blocks, status and warnings. Scripts can normalize for iteration with `const docs = Array.isArray(document) ? document : [document]` and must return the original unchanged value when forwarding the document field. A script that directly dereferences `document.blocks` needs this adjustment to process batches.

The form collects parsed values from the staged snapshots. QuickJS associates the complete frozen value with its source and checks identity and serialized content before accepting a result. The question stays in text. The renderer never supplies paths or parsed bodies at submission. History and reports keep one format/status summary per document. A deserialized summary cannot be submitted as a live document. Existing saved workflows and single-document history need no migration. Document wires to downstream nodes remain unsupported.

## Validation

- Built the renderer and ran the Node suite on Windows and macOS. Tests cover mixed selections, warnings, removal, duplicate audio and video, and the shared image/video field.
- Ran the backend suite including mixed UTF-8 and partial DOCX input, order, provenance, immutable contents, rejected substitutions, and trace redaction. The Windows hard-link fixture required running outside the filesystem sandbox.
- Ran locked desktop host tests and Cargo check on Windows and macOS, the macOS connector tests and a Windows debug build. Windows tests cover native multi-select path decoding.
- Checked the actual renderer in Edge with synthetic bridge data. Isolated Tauri harnesses injected a native drop of synthetic DOCX, XLSX and UTF-8 files. Windows WebView2 submitted all three to a local Input script that verified their order and content twice. The first launch briefly reported inconsistent viewport dimensions before expanding. A second launch reported matching dimensions. WKWebView received all three documents while the Mac was locked and correctly declined foreground-only submission.

The OS picker dialogs and physical Explorer and Finder drag gestures were not manually exercised. No live model or editor was used.
