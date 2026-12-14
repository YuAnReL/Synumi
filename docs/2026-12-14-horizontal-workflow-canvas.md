# Horizontal workflow canvas

The workflow diagram previously grew down the editor while the conversation had a short, capped panel. A horizontal diagram leaves the conversation history with the flexible part of the editor.

## Layout

- The graph groups nodes into columns by execution depth. Branches in the same column stack vertically. Inputs face left and outputs face right. Ports keep their colors and show their modalities on hover.
- The Dashboard places the diagram between the conversation history and the composer. The canvas fits its content within 128–224 CSS pixels. The scrollable history fills the space above it. In built-in workflows with no composer, the diagram is centered vertically.
- The canvas refits when its width or graph topology changes while automatic fitting is active. Manual panning and zooming stay in effect until **Fit** is selected. Long workflows may need zooming to read individual node names.

These changes apply to the shared renderer and graph bundle. Saved workflows and portable packages require no migration. Drafts, built-in graphs, and run reports use the same layout.

## Validation

- All 54 frontend tests passed, including document order, horizontal branches, and compact inspector placement. The graph asset build passed.
- An isolated Windows WebView2 session with the loopback mock provider verified that the built-in graph was centered and that the custom graph sat just above the composer with and without conversation history. It also checked bundled edges, node inspection, focus return with Escape, zoom, fit, and independent history scrolling. At 740 × 520 the canvas still fit the graph, and the composer was reachable by scrolling the editor.
- An isolated macOS WKWebView with a simulated host verified the same layout and graph interactions at 1320 × 820 using synthetic input.
