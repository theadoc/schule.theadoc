# schule.theadoc

Teachers describe an exercise in the workshop and have a web agent create the project files over MCP. They check the preview and share a link. Students open the link directly. Answers and progress stay on the device.

The interface and the generated exercises are German. Code and documentation are English.

## Run locally

You need mise, Rust 1.91 or newer, Node.js with npm and a C compiler for the bundled SQLite. The workshop is written in Preact and TypeScript (`web/workshop`). `build.rs` bundles it with esbuild from `node_modules` at compile time, so `mise run setup` installs the npm packages first.

```sh
mise run setup
mise run dev notunnel   # on localhost
mise run dev tunnel     # behind public HTTPS addresses, for Claude on the web or ChatGPT
```

Accounts are by invitation. `cargo run --locked -- invite` prints a sign-up link that works once and for 14 days; the teacher chooses their email address and a password of at least twelve characters there. There is no confirmation email yet. The operator can also create an account directly with `cargo run --locked -- teacher teacher@example.org`, which prompts for the password. Open [the workshop](http://localhost:3000/workshop) and sign in. A page on another address than `THIA_TEACHER_ORIGIN` (such as `127.0.0.1` instead of `localhost`) redirects there. Under **Einstellungen** a teacher sets their public name for the exercise catalog and their curricula; other curricula stay reachable through „Weitere …“ when assigning topics. Published catalog entries are in the [exercise catalog](http://localhost:3000/catalog). Single exercises open through their share links.

Create a draft with a title. **Web-Agent verbinden** shows the MCP address. For a web agent with remote MCP and OAuth, add it as a custom connector and confirm access in the workshop. Claude on the web needs a public HTTPS address for this. [Claude help on remote MCP](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp)

To connect Claude on the web to the local service:

1. Install [`cloudflared`](https://developers.cloudflare.com/cloudflare-one/connections/connect-networks/downloads/). No Cloudflare account is needed.
2. Run `mise run dev tunnel`. It starts the service behind two Cloudflare quick tunnels, one for the workshop and one for exercises, and prints the workshop and MCP addresses.
3. In claude.ai, add the MCP address under Settings → Connectors → Add custom connector.
4. Work in the workshop on `http://localhost:3000/workshop` as usual. The same process also serves it under the tunnel address; both show the same drafts and update live.

The addresses change on every start, so add the connector again each time and remove the old one. An old connector fails with Cloudflare error 502.

Coding agents in the terminal connect the same way and need no tunnel, because their OAuth callback runs on `localhost`:

```sh
# Claude Code: then run /mcp in a session and sign in
claude mcp add --transport http schule http://localhost:3000/mcp
# Codex
codex mcp add schule --url http://localhost:3000/mcp
codex mcp login schule
```

For the deployed service use `https://schule.theadoc.de/mcp`. The address must be exactly `THIA_TEACHER_ORIGIN` followed by `/mcp`, without a trailing slash and with the same host name; otherwise the sign-in fails. `show_preview` needs MCP Apps, so in the terminal the teacher checks the draft in the workshop. A sign-in lasts 30 days.

Describe the exercise to the agent in the chat and name the draft's title. The agent reads the [file contract](web/contract.md) through `open_draft`, edits the files and checks them with `check`. The server reports every change over server-sent events, and the workshop reloads the preview at once. After **Veröffentlichen** the teacher can copy or deactivate the link. **Erneut veröffentlichen** puts the new state under the same address. A deactivated exercise shows a notice when opened or reloaded.

## Deployment

`cargo build --release --locked` produces one binary with the web files embedded. Run it as a service with access to a persistent SQLite file. For the two public HTTPS hostnames, a reverse proxy such as Caddy terminates TLS and forwards workshop and exercises to their listeners. Use the workshop host as the OAuth and MCP address as well.

| Variable | Local default | In deployment |
| --- | --- | --- |
| `THIA_DATABASE` | `data/interaktiv.sqlite3` | path in the persistent data directory |
| `THIA_TEACHER_ORIGIN` | `http://localhost:3000` | `https://schule.theadoc.de` |
| `THIA_LESSON_ORIGIN` | `http://127.0.0.1:3001` | `https://uebung.theadoc.de` |
| `THIA_TEACHER_BIND` | `127.0.0.1:3000` | internal listener for the workshop host |
| `THIA_LESSON_BIND` | `127.0.0.1:3001` | internal listener for the exercise host |
| `THIA_PREVIEW_BROWSER` | newest `chromium-headless-shell` in the Playwright cache | path to Chrome Headless Shell; empty turns the browser preview off |
| `THIA_PREVIEW_NO_SANDBOX` | – (locally without sandbox, like Playwright) | `1` only if the Chromium sandbox does not start |
| `THIA_CHAT_HOSTS` | `https://claude.ai https://*.claudemcpcontent.com https://chatgpt.com https://*.oaiusercontent.com` | origins of chat apps allowed to embed the preview; empty turns the chat preview off |
| `THIA_LOCAL_TEACHER_BIND`, `THIA_LOCAL_LESSON_BIND` | – | – (development only: also serve the workshop on `localhost` and exercises on `127.0.0.1` at these listeners, next to the public origins) |

The MCP tool `preview` opens drafts in headless Chromium, performs inputs (click, fill, submit, drag, key) and returns a screenshot, element states and runtime errors to the model. The service drives the browser over a pipe; the browser resolves no names and gets every response from the service's memory. It starts on the first call, runs at most two previews at a time and exits after five minutes without calls. Locally, `npx playwright install chromium-headless-shell` is enough.

The MCP tool `show_preview` shows the draft to the teacher directly in the chat (MCP Apps, e.g. Claude and ChatGPT). The embedded page loads the usual exercise frame from the exercise host; runtime errors reach the draft as in the workshop. Progress is not saved there, and publishing still happens in the workshop. Chats without MCP Apps only get a pointer to the workshop.

The hosts must differ, so published exercise code never runs on the origin of the workshop session.

Exercises are ES modules with full DOM access, so they can use SVG, canvas, pointer events and the pinned three.js, d3 and KaTeX that the exercise host serves below `/lib/` (bundled from `node_modules` by `build.rs`). This trust rests on invited, accountable teachers; the frame still keeps an exercise from reaching out:

- It runs in an iframe sandboxed without `allow-same-origin`, so it has an opaque origin and cannot read the player's storage; progress goes through `thia.save` and the player.
- Its CSP allows scripts only with the frame's nonce or from `/lib/`, and no requests at all (`connect-src 'none'`, images only as `data:` or `blob:`).
- `web/frame.js` removes WebRTC and `window.open` before the exercise runs, because CSP does not cover them. Navigation cannot be blocked: the player, workshop, chat and headless previews treat a second load of the frame as navigation away and end the exercise.
- `bundle` in `src/project.rs` rejects scripts, links, event attributes and external URLs in HTML and CSS, imports other than the pinned libraries, and network or navigation APIs in `exercise.js`, so agents get clear errors instead of silently blocked requests. The database holds teacher accounts, drafts, immutable publications and share links. Back it up with SQLite's backup command. No shared source or runtime from another product repository is needed.

Over HTTPS the session cookie is named `__Host-thia_session`, so other subdomains cannot set it. Sign-ins are limited to 30 per minute per client address (IPv6 per /64 network) and to 10 failures per account in 15 minutes. Behind the proxy, the last `X-Forwarded-For` entry counts as the client address.

### Server

The service runs on the VPS that theadoc-infra prepares, next to theadoc and Olymp: the workshop at `https://schule.theadoc.de`, exercises at `https://uebung.theadoc.de`. To deploy, run this on a machine with Docker or Podman:

```sh
mise run deploy      # or: bash deploy/deploy.sh root@theadoc.de schule.theadoc.de uebung.theadoc.de
```

The mise task refuses to deploy a checkout with uncommitted changes.

The script installs the npm packages in a `node:24-bookworm` container and builds the binary in a `rust:1.91.1-bookworm` container; the VPS compiles nothing. It copies the binary over SSH and runs `deploy/install.sh`, which installs the systemd service `schule-theadoc` with its own system user and settings in `/etc/schule-theadoc.env`. The database is `/var/lib/schule-theadoc/schule.sqlite3`, and theadoc-infra snapshots it nightly. The script also downloads a pinned Chrome Headless Shell to `/opt/schule-theadoc` and grants it, through an AppArmor profile, the user namespaces its sandbox needs on Ubuntu 24.04 and newer. Caddy gets `/etc/caddy/sites/schule.caddy`. On the VPS, `schule-invite` prints a sign-up link for a teacher, and `schule-teacher teacher@example.org` creates an account directly.

## Tests

```sh
npm ci
cargo test --locked
npm run check
node --test tests/progress.mjs
npx playwright install chromium
npm test
```

The Playwright test starts the service with two loopback listeners and temporary teacher accounts. `npm test` builds with `cargo build --locked` first and uses `target/debug/schule-theadoc` by default. `npm run check` type-checks the workshop. `THIA_BINARY` and `THIA_BROWSER` override the paths for the service and Chromium. The checks performed are listed in the [implementation plan](implementation_plan.md).

## Exercise catalog and demos

The workshop assigns drafts to topics from Kerncurricula and Rahmenlehrpläne and filters by them:

| State | Subject | Curriculum | Structure |
| --- | --- | --- | --- |
| Berlin-Brandenburg | Mathematik | [Rahmenlehrplan 1–10, Teil C Mathematik, Fassung 2023](https://bildungsserver.berlin-brandenburg.de/rlp-online/c-faecher/mathematik/) | Niveaustufe A–H › Themenbereich › table column › content (chapter 3) |
| Niedersachsen | Französisch | [Kerncurriculum Französisch Sek I 2025](https://cuvo.nibis.de/index.php?p=detail_view&docid=2235) | Schuljahrgänge 6/7, 8/9, 10 › Themenfeld or Kompetenzbereich › Kompetenz (chapters 2.2 and 3) |
| Niedersachsen | Mathematik | [Kerncurriculum Mathematik Gymnasium 2015](https://cuvo.nibis.de/index.php?p=detail_view&docid=1779) | Lernbereiche (chapter 3.3), prepared from Gestalts |
| Niedersachsen | Physik | [Kerncurriculum Naturwissenschaften Gymnasium 2015](https://cuvo.nibis.de/index.php?p=detail_view&docid=1061) | Doppeljahrgang › Themenbereich › Fachwissen (chapter 2.3.3) |

Each curriculum is a self-contained file in `curricula/` with metadata (state, subject, source, name, kind of the top level) and a topic tree. Top-level entries carry a short form (`short`, such as "5/6" or "D") for paths and filters. When two curricula share a subject, the workshop adds the state ("Mathematik · Berlin-Brandenburg"). `src/curriculum.rs` embeds the files and syncs them with the database at startup. Another curriculum needs only a new file and an entry in `SOURCES`. The scripts in `curricula/tools/` generate the Physik, Französisch and Berlin files from the curriculum PDFs (`pdftotext`, `pdftocairo`); each script names its source. Entry IDs stay stable.

A catalog release holds a selection of the saved topics and a public name. Teachers copy the published state into their workshop and create their own student link there if needed.

The demos in `demos/` are embedded in the binary. First create a regular account with the `teacher` command, then publish all demos in one step:

```sh
cargo run --locked -- seed-demos teacher@example.org   # locally
schule-seed-demos teacher@example.org                  # on the VPS
```

The command creates one draft per demo for that account, assigns the curriculum entry from `draft.json` and publishes it in the catalog under **schule.theadoc**. Running it again updates the existing drafts and catalog entries instead of adding new ones. This skips the agent and preview steps; a full run through them on staging stays possible by hand.
