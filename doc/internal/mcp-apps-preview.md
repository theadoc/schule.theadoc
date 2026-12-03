# Exercise preview in the chat (MCP Apps)

Status: implemented November 2026. Tested against a simulated host in `tests/workflow.mjs`. Not yet tested in claude.ai or ChatGPT.

## Goal

The teacher sees and tries the current draft inside the conversation with Claude or ChatGPT, without switching to the workshop. The `preview` tool gives the *model* a screenshot and element states from headless Chromium. `show_preview` gives the *teacher* the live exercise in the chat. The two complement each other.

## Mechanism

This follows MCP Apps, the UI extension of MCP, stable spec 2026-01-26 (github.com/modelcontextprotocol/ext-apps).

- `initialize` declares `resources`.
- `resources/list` and `resources/read` serve `ui://thia/vorschau` as `text/html;profile=mcp-app` (`web/chat.html`). Its `_meta.ui.csp.frameDomains` is the lesson origin, and `prefersBorder` is true.
- `show_preview {draft}` links the view through `_meta.ui.resourceUri`.
  - `content` is a short text for the model and for clients without MCP Apps. It points to the workshop and never contains the preview URL.
  - `structuredContent` goes only to the view: `{draft, title, version, url, expires}`, or `validationError` instead of the URL.
- `report_preview_error {draft, version, message}` has `_meta.ui.visibility: ["app"]`. The view uses it to store runtime errors as draft diagnostics, the same way the workshop does.

## View (`web/chat.html`)

- Handshake: `ui/initialize`, then `ui/notifications/initialized`. The view then waits for `ui/notifications/tool-result`.
- Embedding: the view loads the signed preview URL in an iframe with `sandbox="allow-scripts allow-forms"` and appends `&host=<its own origin>`. It follows the same frame protocol as `web/player.js`: `thia:ready`, `thia:init` with no progress, `thia:running`, `thia:height`. It ignores `thia:save`.
- Errors: on `thia:failed` the view shows an error, sends `ui/update-model-context` with the message and calls `report_preview_error`. Failures of these host calls are ignored, because hosts differ in what they support.
- Expiry and reload: signed URLs last five minutes. An old chat message carries an expired URL, so the view calls `show_preview` again through the host. The "Neu laden" button does the same after the 10-second load timeout.

## Decisions

- **URL, not srcdoc.** A srcdoc frame would inherit the host's CSP for the view, which would neither allow the frame's nonce'd exercise module nor the pinned libraries from `/lib/`. Loading the frame from the lesson origin gives it its own CSP.
- **`host` parameter on `/preview/{id}`.** The parameter is accepted only if it is an exact `https` origin that matches `THIA_CHAT_HOSTS`. `*.` stands for any subdomain. Anything else returns 404. With a valid `host`:
  - `config.parent` becomes that origin, so `frame.js` keeps its strict origin checks.
  - `frame-ancestors` becomes the whole `THIA_CHAT_HOSTS` list, because it checks every ancestor, including the top-level chat page.
  - The signature does not cover `host`. Holding a signed URL only lets it be framed by the configured chat hosts.
- **Submit emulation in chat frames (`config.chat`).** Sandbox flags are inherited through nested frames. The spec only requires `allow-scripts allow-same-origin` for the view, and without `allow-forms` the browser drops a form submission before any `submit` event fires. In chat frames, `frame.js` therefore handles clicks on submit buttons and Enter in an input itself: it checks `reportValidity()` and dispatches a `SubmitEvent`. Workshop, student player and headless preview do not change.
- **The model's eyes stay `preview`.** Hosts differ in whether they accept images from a view as model context.

## Open points

- Test in claude.ai and ChatGPT:
  - the real sandbox origins (are they covered by `THIA_CHAT_HOSTS`?);
  - whether `location.origin` in the view is a real origin (`allow-same-origin`) and not `null`;
  - whether the exercise module and the libraries from `/lib/` load in the nested sandbox;
  - whether `ui/update-model-context` arrives.
- The simulated host in the Playwright test grants `local-network-access`, because the test lesson origin is on loopback. Public deployments are not affected.
