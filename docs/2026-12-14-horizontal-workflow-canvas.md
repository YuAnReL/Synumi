# Horizontal workflow canvas

The workflow diagram previously grew down the editor while the conversation had a short, capped panel. A horizontal diagram leaves the conversation with the flexible part of the editor and puts its history next to the message box.

## Layout

- The graph groups nodes into columns by execution depth. Branches in the same column stack vertically. Inputs face left and outputs face right. Ports keep their colors and show their modalities on hover.
- The Dashboard places the diagram above the conversation. The graph renderer sizes the canvas to its fitted content within 128–224 CSS pixels. Conversation history scrolls in the remaining space between the graph and the composer.
- The canvas refits when its width or graph topology changes while automatic fitting is active. Manual panning and zooming stay in effect until **Fit** is selected. Long workflows may need zooming to read individual node names.

These changes apply to the shared renderer and graph bundle. Saved workflows and portable packages require no migration. Drafts, built-in graphs, and run reports use the same layout.

## Validation

- All 53 frontend tests passed, including horizontal branch and compact inspector tests. The graph asset build passed.
- The Windows test executable embedded the rebuilt assets. A WebView2 session with the loopback mock provider verified the built-in graph, the branched draft, bundled edges, node inspection, focus return with Escape, zoom, fit, and independently scrolling conversation history. A 1320 × 820 viewport showed a 128 px graph canvas and about 298 px of conversation history. At 740 × 520 the canvas still fit the graph, and the composer was reachable by scrolling the editor.
- An isolated macOS WKWebView with a simulated host verified the same wide-window graph and conversation interactions. Its graph canvas was 128 px tall and its history was 333 px tall. The macOS check exercised the renderer in WebKit using synthetic input.
