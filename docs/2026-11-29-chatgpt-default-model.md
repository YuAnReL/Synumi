# ChatGPT default model during catalog outages

Settings previously required the active ChatGPT account's model catalog before a model could be saved. The native host also fetched that catalog before every refinement. An outage in the catalog could therefore block configuration and refinement even when an account had authorized plan usage.

The host sends the refinement engine's built-in default, `gpt-6-luna`, to Settings. An authorized connection sees it while the model list is loading and can save it if loading fails. Refreshing the list preserves an earlier selection if the account offers it. A successful catalog response determines which IDs appear in the picker. Changing the saved model requires an explicit save.

The default model uses the active account's token and plan-usage authorization. Its refinement request goes directly to the provider, which enforces model access. Other model IDs still require catalog membership before saving and refinement. The settings file continues to store a model ID string, so older settings need no migration.

## Validation

- All 29 renderer and tray tests passed. They cover the default before the catalog resolves, saving it during an outage, retaining a current selection when the catalog recovers, and saving a new model.
- The 17 backend tests, locked Mac check, and 21 Mac host tests passed. The account test verifies that the default can obtain authorization during a synthetic catalog outage and still requires plan-usage permission.
- The locked Windows check and release build passed. Windows ran 25 host tests with the live issuer probe skipped. The embedded Settings page in WebView2 saved the default on catalog failure, then saved an explicit selection after refresh, using a simulated account.

Model access for a real account remains subject to the provider's response. Validation used synthetic data and made no live model calls.
