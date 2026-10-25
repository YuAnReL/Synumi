# Review card prototype

Open `index.html` in a browser. This is an interactive, local preview of a card immediately above a chat composer. It does not modify Codex, call an LLM, or send any text outside the page.

Press **Enter** to open the card. The example refinement appears after a short simulated delay. Choose **Send refined**, **Send original**, or **Keep editing**. Sending adds only a local preview bubble; keeping editing, closing the card, or pressing **Escape** preserves the draft. **Shift+Enter** adds a newline. An unchanged example and a refinement failure are available in the example selector. Custom text remains unchanged in the preview.

The card slides up, limits its text height with scrolling, supports narrow views and light/dark themes, and respects reduced-motion preferences. The original wording is available in a disclosure below the refinement. Nothing sends automatically.

## Integration boundary

This preview owns its composer to demonstrate the earlier design. The production app is the [standalone Electron companion](../../frontend/ui/electron/README.md), which captures a focused input on an explicit shortcut and applies the reviewed wording back to that input.

The earlier Word Refiner VS Code extension and its sidebar card have been [removed](../../docs/2026-10-25-remove-vscode-extension.md). This prototype has no dependency on that integration, and editing it does not change the production Electron UI.
