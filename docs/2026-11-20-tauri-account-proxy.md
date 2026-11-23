# ChatGPT authorization and Windows proxies

After browser authorization, Tauri previously made token and discovery requests through Node's default fetch. On the affected Windows host, that request path returned HTTP 403 for the public issuer metadata. The configured HTTPS proxy returned HTTP 200 for the same URL. The browser and the desktop authorization process could therefore get different network results.

The desktop account component now sends account HTTP requests through the existing Python runtime, which honors environment proxies and the Windows proxy settings. The transport accepts only HTTPS requests to the two OpenAI account and API hosts, refuses redirects, and bounds replies. Account credentials still travel through private process input and output. OAuth state, PKCE, identity checks and Windows credential storage retain their existing behavior. Network failures surface a fixed message in Settings without logging service bodies or credentials.

Normal Windows launches keep the existing account store. The mock-provider preview uses a disposable store that is deleted on exit. The repair requires no credential migration.

Validation compares the public issuer response with and without the configured proxy and checks the new worker using public metadata. Automated tests use artificial OAuth responses and verify that redirects are refused and error bodies are withheld. Signing in with a real account is left to the user.
