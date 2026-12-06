import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { chromium } from "playwright";

const password = "Lokales Testpasswort 42!";
const emailA = "lehrkraft-a@example.test";
const emailB = "lehrkraft-b@example.test";
const verifier = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMN";
const challenge = createHash("sha256").update(verifier).digest("base64url");

const original = `
<main class="karte">
  <h1>Brüche vergleichen</h1>
  <p id="anweisung">Welcher Bruch ist größer: 1/2 oder 1/4?</p>
  <img src="assets/markierung.png" alt="Markierung">
  <form id="aufgabe">
    <label for="antwort">Deine Antwort</label>
    <input id="antwort" autocomplete="off" required>
    <button type="submit">Antwort prüfen</button>
  </form>
  <p id="feedback" role="status"></p>
  <p id="isolation" hidden></p>
</main>`;
const revised = original.replace(
  "Welcher Bruch ist größer: 1/2 oder 1/4?",
  "Schreibe den größeren Bruch als Zähler/Nenner: 1/2 oder 1/4.",
);
const script = `
const $ = id => document.getElementById(id);
const saved = thia.load();
function show(answer) {
  const correct = answer.trim() === "1/2";
  $("feedback").textContent = correct ? "Richtig! Ein Halb ist größer als ein Viertel." : "Versuch es noch einmal.";
}
if (saved) {
  $("antwort").value = saved.antwort;
  show(saved.antwort);
}
$("aufgabe").addEventListener("submit", () => {
  const value = $("antwort").value;
  show(value);
  thia.save({ antwort: value });
});
`;
const pixel = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aKrsAAAAASUVORK5CYII=";

async function socket() {
  const server = createServer();
  await new Promise((resolve, reject) => server.listen(0, "127.0.0.1", resolve).once("error", reject));
  return server;
}

async function eventually(assertion) {
  const end = Date.now() + 10000;
  do {
    try { return await assertion(); }
    catch (error) {
      if (Date.now() >= end) throw error;
      await delay(100);
    }
  } while (true);
}

async function response(request, status) {
  const result = await request;
  assert.equal(typeof result.status === "function" ? result.status() : result.status, status, await (result.clone?.() ?? result).text());
  return result;
}

test("teacher publishes, revises and disables a German exercise written only over MCP", async t => {
  const directory = await mkdtemp(join(tmpdir(), "thia-interaktiv-"));
  t.after(() => rm(directory, { recursive: true, force: true }));
  const [teacherSocket, lessonSocket] = await Promise.all([socket(), socket()]);
  const teacherPort = teacherSocket.address().port;
  const lessonPort = lessonSocket.address().port;
  teacherSocket.close();
  lessonSocket.close();
  const teacher = `http://localhost:${teacherPort}`;
  const lesson = `http://127.0.0.1:${lessonPort}`;
  const resource = teacher + "/mcp";
  const origin = { Origin: teacher };
  const executable = process.env.THIA_BINARY || "target/debug/schule-theadoc";
  const env = {
    ...process.env,
    THIA_DATABASE: join(directory, "interaktiv.sqlite3"),
    THIA_TEACHER_ORIGIN: teacher, THIA_LESSON_ORIGIN: lesson,
    THIA_TEACHER_BIND: `127.0.0.1:${teacherPort}`, THIA_LESSON_BIND: `127.0.0.1:${lessonPort}`,
  };
  for (const email of [emailA, emailB]) {
    const account = spawnSync(executable, ["teacher", email], { env, input: password + "\n", encoding: "utf8" });
    assert.equal(account.status, 0, account.stderr || account.error?.message);
  }
  const server = spawn(executable, { env, stdio: ["ignore", "ignore", "inherit"] });
  const exited = new Promise(resolve => server.once("exit", resolve));
  t.after(async () => { server.kill(); await exited; });
  await eventually(() => response(fetch(teacher + "/login"), 200));

  const browser = await chromium.launch({ executablePath: process.env.THIA_BROWSER });
  t.after(() => browser.close());
  const owner = await browser.newContext();
  const otherTeacher = await browser.newContext();
  const student = await browser.newContext();
  const workshop = await owner.newPage();
  const otherWorkshop = await otherTeacher.newPage();
  const pupil = await student.newPage();
  for (const page of [workshop, otherWorkshop, pupil]) page.setDefaultTimeout(7500);

  const rpc = async (access, method, params, requestId = 1) => {
    const headers = { "Content-Type": "application/json", Accept: "application/json, text/event-stream", "MCP-Protocol-Version": "2025-11-25" };
    if (access) headers.Authorization = "Bearer " + access;
    const payload = { jsonrpc: "2.0", method, params };
    if (requestId !== null) payload.id = requestId;
    return fetch(resource, { method: "POST", headers, body: JSON.stringify(payload) });
  };
  const tool = async (access, name, args = {}, error = false) => {
    const result = await (await response(rpc(access, "tools/call", { name, arguments: args }), 200)).json();
    assert.equal(result.result.isError === true, error, JSON.stringify(result));
    return error ? result.result.content[0].text : JSON.parse(result.result.content[0].text);
  };

  let client, access, refresh, otherAccess;
  await t.test("OAuth discovery, browser consent, PKCE exchange, rotation and MCP handshake", async () => {
    const blocked = await response(rpc(null, "tools/list"), 401);
    assert.match(blocked.headers.get("www-authenticate"), /oauth-protected-resource\/mcp/);
    const metadata = await (await fetch(teacher + "/.well-known/oauth-protected-resource/mcp")).json();
    assert.equal(metadata.resource, resource);
    const authorization = await (await fetch(metadata.authorization_servers[0] + "/.well-known/oauth-authorization-server")).json();
    assert.equal(authorization.issuer, teacher);
    const callback = lesson + "/callback";
    client = await (await response(fetch(authorization.registration_endpoint, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ client_name: "Lokaler MCP-Prüfclient", redirect_uris: [callback], token_endpoint_auth_method: "none" }),
    }), 201)).json();

    const token = fields => fetch(authorization.token_endpoint, {
      method: "POST",
      body: new URLSearchParams({ client_id: client.client_id, resource, ...fields }),
    });
    async function connect(page, email) {
      const state = "test+state/";
      const args = new URLSearchParams({
        client_id: client.client_id, redirect_uri: callback, response_type: "code",
        code_challenge: challenge, code_challenge_method: "S256", resource, scope: "drafts", state,
      });
      await page.route(callback + "?*", route => route.fulfill({ body: "OAuth callback" }));
      await page.goto(authorization.authorization_endpoint + "?" + args);
      assert.equal(new URL(page.url()).pathname, "/login");
      await page.getByLabel("E-Mail").fill(email);
      await page.getByLabel("Passwort").fill(password);
      await page.getByRole("button", { name: "Anmelden" }).click();
      await page.getByText("Lokaler MCP-Prüfclient", { exact: true }).waitFor();
      await page.getByRole("button", { name: "Zugriff erlauben" }).click();
      await page.waitForURL(callback + "?*");
      const query = new URL(page.url()).searchParams;
      assert.equal(query.get("state"), state);
      const grant = { grant_type: "authorization_code", code: query.get("code"), redirect_uri: callback };
      await response(token({ ...grant, code_verifier: "x".repeat(43) }), 400);
      const tokens = await (await response(token({ ...grant, code_verifier: verifier }), 200)).json();
      await response(token({ ...grant, code_verifier: verifier }), 400);
      return tokens;
    }

    const first = await connect(workshop, emailA);
    const second = await connect(otherWorkshop, emailB);
    otherAccess = second.access_token;
    const rotate = { grant_type: "refresh_token", refresh_token: first.refresh_token };
    const replacement = await (await response(token(rotate), 200)).json();
    await response(token(rotate), 400);
    await response(rpc(first.access_token, "tools/list"), 401);
    access = replacement.access_token;
    refresh = replacement.refresh_token;
    const result = await (await response(rpc(access, "initialize", { protocolVersion: "2025-11-25" }), 200)).json();
    assert.equal(result.result.protocolVersion, "2025-11-25");
    await response(rpc(access, "notifications/initialized", {}, null), 202);
    const tools = await (await response(rpc(access, "tools/list"), 200)).json();
    assert.deepEqual(tools.result.tools.map(tool => tool.name), [
      "list_drafts", "new_draft", "open_draft", "read_file", "write_file", "delete_file", "check",
      "show_preview", "report_preview_error", "preview", "find_topics", "set_placements",
    ]);
  });

  let draft, version, share, firstFrame, editedFrame;
  const write = async (path, content) => {
    const result = await tool(access, "write_file", { draft, version, path, content });
    version = result.version;
  };
  const check = () => tool(access, "check", { draft });

  await t.test("teacher ownership, incomplete project and preview diagnostics", async () => {
    await workshop.goto(teacher + "/workshop");
    await workshop.getByText("Neuer Entwurf", { exact: true }).click();
    await workshop.getByLabel("Titel", { exact: true }).fill("Brüche vergleichen");
    await workshop.getByRole("button", { name: "Entwurf anlegen" }).click();
    await workshop.getByText("Entwurf angelegt.", { exact: true }).waitFor();

    [{ id: draft, version }] = await tool(access, "list_drafts");
    const opened = await tool(access, "open_draft", { draft });
    assert.equal(opened.brief, "");
    assert.match(opened.contract, /thia.save/);
    assert.deepEqual(opened.files, []);
    assert.equal((await check()).ok, false);
    await workshop.getByText("index.html fehlt oder ist leer.", { exact: true }).waitFor();

    const ownerRequest = workshop.request;
    const otherRequest = otherWorkshop.request;
    const endpoint = teacher + "/api/drafts/" + draft;
    assert.equal((await ownerRequest.post(endpoint + "/publish", { headers: origin, data: { version } })).status(), 400);
    assert.equal((await ownerRequest.post(endpoint + "/disable", { headers: { Origin: lesson } })).status(), 403);
    assert.equal((await otherRequest.get(endpoint)).status(), 404);
    for (const action of ["publish", "disable", "diagnostics"]) {
      assert.equal((await otherRequest.post(endpoint + "/" + action, { headers: origin, data: { version, message: "Test" } })).status(), 404);
    }
    assert.deepEqual(await tool(otherAccess, "list_drafts"), []);
    for (const name of ["open_draft", "read_file", "write_file", "delete_file", "check"]) {
      assert.match(await tool(otherAccess, name, { draft, path: "index.html", version, content: original }, true), /nicht gefunden/);
    }
    const second = await tool(otherAccess, "new_draft", { title: "Zweiter Entwurf", brief: "Nur Lehrkraft B." });
    assert.match(await tool(access, "open_draft", { draft: second.id }, true), /nicht gefunden/);
    await tool(access, "publish", { draft }, true);
    assert.equal((await fetch(endpoint + "/publish", {
      method: "POST", headers: { ...origin, Authorization: "Bearer " + access, "Content-Type": "application/json" },
      body: JSON.stringify({ version }),
    })).status, 401);

    await write("index.html", original);
    await write("assets/markierung.png", pixel);
    await write("style.css", ".karte { padding: 1rem; }\ninput { display: block; }");
    await write("lesson.json", '{"progressVersion":1}');
    await write("exercise.js", 'throw new Error("Absichtlicher Vorschaufehler");');
    const preview = (await (await ownerRequest.get(endpoint)).json()).preview;
    assert.equal((await fetch(preview.split("?")[0] + "?version=" + version + "&expires=9999999999&key=ungültig")).status, 404);
    await workshop.getByText("Absichtlicher Vorschaufehler", { exact: true }).waitFor();
    await eventually(async () => assert.equal((await check()).previewError, "Absichtlicher Vorschaufehler"));
    assert.equal((await ownerRequest.post(endpoint + "/publish", { headers: origin, data: { version } })).status(), 400);
  });

  const traffic = [];
  student.on("request", request => {
    // Chromium can report local worker blobs alongside network requests.
    if (request.resourceType() === "script" && new URL(request.url()).protocol === "blob:") return;
    traffic.push({ url: request.url(), method: request.method(), body: request.postData() });
  });
  const activity = page => page.frameLocator("iframe");
  const ready = page => page.locator("iframe").waitFor({ state: "visible" });

  await t.test("publish, submit, local reload, and block a network request", async () => {
    // Written around the package checks, to reach the CSP that is the actual boundary.
    const probe = `
document.defaultView["fe" + "tch"]("htt" + ${JSON.stringify(teacher.slice(3) + "/network-check")})
  .then(() => { $("isolation").textContent = "Netzwerk erreichbar"; })
  .catch(() => { $("isolation").textContent = "Netzwerk gesperrt"; });
`;
    await write("exercise.js", script + probe);
    assert.equal((await check()).ok, true);
    const shown = await (await response(rpc(access, "tools/call", { name: "preview", arguments: {
      draft, width: 390, actions: [{ action: "fill", id: "antwort", value: "1/2" }, { action: "submit", id: "aufgabe" }],
    } }), 200)).json();
    const [report, image] = shown.result.content;
    const details = JSON.parse(report.text);
    assert.equal(details.ok, true, report.text);
    assert.equal(details.steps[1].changed.find(element => element.id === "feedback").text, "Richtig! Ein Halb ist größer als ein Viertel.");
    assert.equal(image.mimeType, "image/png");
    assert.equal(Buffer.from(image.data, "base64").readUInt32BE(16), 390);
    await tool(access, "write_file", { draft, version: version - 1, path: "index.html", content: revised }, true);
    assert.equal((await tool(access, "read_file", { draft, path: "index.html" })).content, original);
    await ready(workshop);
    await activity(workshop).getByText("Welcher Bruch ist größer:", { exact: false }).waitFor();
    await workshop.getByRole("button", { name: "Veröffentlichen", exact: true }).click();
    await workshop.getByText("Übung veröffentlicht.", { exact: true }).waitFor();
    share = await workshop.getByRole("link", { name: "Übung öffnen" }).getAttribute("href");
    assert.match(share, new RegExp(`^${lesson}/l/[A-Za-z0-9_-]+$`));

    assert.equal((await pupil.goto(share)).status(), 200);
    await ready(pupil);
    firstFrame = await pupil.locator("iframe").getAttribute("src");
    const exercise = activity(pupil);
    await eventually(async () => assert.equal(await exercise.getByRole("img").evaluate(image => image.naturalWidth), 1));
    await exercise.locator("#isolation").waitFor({ state: "attached" });
    await eventually(async () => assert.equal(await exercise.locator("#isolation").textContent(), "Netzwerk gesperrt"));
    assert.equal(await exercise.getByLabel("Deine Antwort").inputValue(), "");
    await exercise.getByLabel("Deine Antwort").fill("1/4");
    await exercise.getByRole("button", { name: "Antwort prüfen" }).click();
    await exercise.getByText("Versuch es noch einmal.", { exact: true }).waitFor();
    await exercise.getByLabel("Deine Antwort").fill("1/2");
    await exercise.getByRole("button", { name: "Antwort prüfen" }).click();
    await exercise.getByText("Richtig! Ein Halb ist größer als ein Viertel.", { exact: true }).waitFor();
    const progressKey = await pupil.locator("main").getAttribute("data-progress");
    await eventually(async () => assert.equal(await pupil.evaluate(key => localStorage.getItem(key), progressKey), '{"antwort":"1/2"}'));
    await pupil.reload();
    await exercise.getByText("Richtig! Ein Halb ist größer als ein Viertel.", { exact: true }).waitFor();
    assert.equal(await exercise.getByLabel("Deine Antwort").inputValue(), "1/2");

    const fresh = await browser.newContext();
    try {
      const page = await fresh.newPage();
      await page.goto(share);
      await ready(page);
      assert.equal(await activity(page).getByLabel("Deine Antwort").inputValue(), "");
    } finally { await fresh.close(); }
  });

  await t.test("chat preview runs as an MCP Apps view and reports runtime errors", async () => {
    // Simulate an MCP Apps host: chat page, view on its own sandbox origin with
    // the spec's default CSP plus frameDomains, and the real exercise frame inside.
    const chatHost = "https://claude.ai";
    const viewOrigin = "https://a1b2.claudemcpcontent.com";
    const read = await (await response(rpc(access, "resources/read", { uri: "ui://thia/vorschau" }), 200)).json();
    const [view] = read.result.contents;
    assert.equal(view.mimeType, "text/html;profile=mcp-app");
    assert.deepEqual(view._meta.ui.csp.frameDomains, [lesson]);
    const showPreview = async () =>
      (await (await response(rpc(access, "tools/call", { name: "show_preview", arguments: { draft } }), 200)).json()).result;
    // The lesson origin is on loopback here, so allow the public chat origins to frame it.
    const context = await browser.newContext({ permissions: ["local-network-access"] });
    try {
      let toolResult;
      await context.exposeBinding("callTool", async (_, params) =>
        (await (await response(rpc(access, "tools/call", params), 200)).json()).result);
      await context.exposeBinding("toolResult", () => toolResult);
      await context.route(viewOrigin + "/**", route => route.fulfill({
        contentType: "text/html",
        headers: { "Content-Security-Policy": `default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self' data:; connect-src 'none'; frame-src ${view._meta.ui.csp.frameDomains.join(" ")}` },
        body: view.text,
      }));
      await context.route(chatHost + "/**", route => route.fulfill({ contentType: "text/html", body: `<!doctype html>
<iframe id="view" src="${viewOrigin}/view" sandbox="allow-scripts allow-same-origin" style="width:800px;height:900px"></iframe>
<script>
window.hostLog = [];
const view = document.getElementById("view");
addEventListener("message", async event => {
  if (event.source !== view.contentWindow) return;
  const message = event.data;
  hostLog.push(message);
  const send = data => view.contentWindow.postMessage({ jsonrpc: "2.0", ...data }, "*");
  if (message.method === "ui/initialize") send({ id: message.id, result: { protocolVersion: "2026-01-26", hostCapabilities: {}, hostInfo: { name: "test" }, hostContext: {} } });
  else if (message.method === "ui/notifications/initialized") send({ method: "ui/notifications/tool-result", params: await toolResult() });
  else if (message.method === "tools/call") send({ id: message.id, result: await callTool(message.params) });
  else if (message.id !== undefined) send({ id: message.id, result: {} });
});
</script>` }));
      const chat = await context.newPage();
      chat.setDefaultTimeout(7500);
      const exercise = chat.frameLocator("#view").frameLocator("#activity");

      toolResult = await showPreview();
      assert.equal(JSON.parse(toolResult.content[0].text).ok, true);
      await chat.goto(chatHost + "/chat");
      // The host sandbox lacks allow-forms; the frame emulates both kinds of submit.
      await exercise.getByLabel("Deine Antwort").fill("1/4");
      await exercise.getByLabel("Deine Antwort").press("Enter");
      await exercise.getByText("Versuch es noch einmal.", { exact: true }).waitFor();
      await exercise.getByLabel("Deine Antwort").fill("1/2");
      await exercise.getByRole("button", { name: "Antwort prüfen" }).click();
      await exercise.getByText("Richtig! Ein Halb ist größer als ein Viertel.", { exact: true }).waitFor();
      const frameSrc = await chat.frameLocator("#view").locator("#activity").getAttribute("src");
      assert.ok(frameSrc.startsWith(lesson + "/preview/") && frameSrc.endsWith("&host=" + encodeURIComponent(viewOrigin)));
      const log = await chat.evaluate(() => hostLog.map(message => message.method));
      assert.ok(log.includes("ui/notifications/size-changed"));

      // An old chat message carries an expired URL; the view fetches a fresh one.
      toolResult = { ...toolResult, structuredContent: { ...toolResult.structuredContent, expires: 0 } };
      await chat.reload();
      await exercise.getByLabel("Deine Antwort").waitFor();
      assert.ok((await chat.evaluate(() => hostLog)).some(message => message.method === "tools/call" && message.params.name === "show_preview"));

      const working = (await tool(access, "read_file", { draft, path: "exercise.js" })).content;
      await write("exercise.js", 'throw new Error("Absichtlicher Chatfehler");');
      toolResult = await showPreview();
      await chat.reload();
      await chat.frameLocator("#view").getByText("Die Übung konnte nicht ausgeführt werden.", { exact: false }).waitFor();
      await eventually(async () => {
        const context = (await chat.evaluate(() => hostLog)).find(message => message.method === "ui/update-model-context");
        assert.match(context.params.content[0].text, /Absichtlicher Chatfehler/);
      });
      await eventually(async () => assert.equal((await check()).previewError, "Absichtlicher Chatfehler"));
      await write("exercise.js", working);
    } finally { await context.close(); }
  });

  await t.test("revision isolation, atomic failed publish, and progress compatibility", async () => {
    await write("index.html", revised);
    await ready(workshop);
    await activity(workshop).getByText("Schreibe den größeren Bruch", { exact: false }).waitFor();
    await pupil.reload();
    await activity(pupil).getByText("Welcher Bruch ist größer:", { exact: false }).waitFor();
    assert.equal(await pupil.locator("iframe").getAttribute("src"), firstFrame);

    await write("exercise.js", "const =");
    const { validationError } = await check();
    assert.match(validationError, /exercise.js/);
    await workshop.getByText(validationError, { exact: true }).waitFor();
    assert.equal((await workshop.request.post(teacher + "/api/drafts/" + draft + "/publish", {
      headers: origin, data: { version },
    })).status(), 400);
    assert.equal((await fetch(lesson + firstFrame)).status, 200);
    await write("exercise.js", script);
    await ready(workshop);
    await workshop.getByRole("button", { name: "Erneut veröffentlichen" }).click();
    await workshop.getByText("Der Link zeigt die aktuelle Veröffentlichung.", { exact: true }).waitFor();
    assert.equal(await workshop.getByRole("link", { name: "Übung öffnen" }).getAttribute("href"), share);

    await pupil.reload();
    await activity(pupil).getByText("Schreibe den größeren Bruch", { exact: false }).waitFor();
    await activity(pupil).getByText("Richtig! Ein Halb ist größer als ein Viertel.", { exact: true }).waitFor();
    assert.equal(await activity(pupil).getByLabel("Deine Antwort").inputValue(), "1/2");
    editedFrame = await pupil.locator("iframe").getAttribute("src");
    assert.notEqual(editedFrame, firstFrame);

    await write("lesson.json", '{"progressVersion":2}');
    await workshop.getByText("Der Link zeigt die bisherige Veröffentlichung.", { exact: true }).waitFor();
    await workshop.getByRole("button", { name: "Erneut veröffentlichen" }).click();
    await workshop.getByText("Der Link zeigt die aktuelle Veröffentlichung.", { exact: true }).waitFor();
    await pupil.reload();
    await ready(pupil);
    assert.equal(await activity(pupil).getByLabel("Deine Antwort").inputValue(), "");
  });

  await t.test("catalog preview, stale copy, and independent student link", async catalogTest => {
    const endpoint = teacher + "/api/drafts/" + draft;
    const entry = "outline-entry-07fab0dd660c0d97";
    await response(workshop.request.put(endpoint + "/placements", { headers: origin, data: { placements: [{ entry, relevance: 3 }] } }), 204);
    await response(workshop.request.put(endpoint + "/placements", { headers: origin, data: { placements: [{ entry: "unknown" }] } }), 400);
    await response(workshop.request.put(endpoint + "/placements", { headers: origin, data: { placements: [{ entry, relevance: 4 }] } }), 400);
    const listing = async () => (await (await response(workshop.request.post(endpoint + "/catalog", {
      headers: origin, data: { version, byline: "schule.theadoc", consent: true },
    }), 200)).json()).id;
    const id = await listing();
    const url = teacher + "/catalog/" + id;
    const visitor = await browser.newContext();
    catalogTest.after(() => visitor.close());
    const demo = await visitor.newPage();
    await demo.goto(url);
    await demo.locator(".topics .tag.fit", { hasText: "Kernthema" }).waitFor();
    await ready(demo);
    await activity(demo).getByLabel("Deine Antwort").fill("1/2");
    await activity(demo).getByRole("button", { name: "Antwort prüfen" }).click();
    await activity(demo).getByText("Richtig!", { exact: false }).waitFor();
    const oldFrame = await demo.locator("iframe").getAttribute("src");
    await otherWorkshop.goto(url);
    const stale = await otherWorkshop.locator('input[name="revision"]').getAttribute("value");
    assert.equal(await listing(), id);
    await response(fetch(oldFrame), 404);
    await response(otherWorkshop.request.post(url + "/copy", {
      headers: origin, form: { revision: stale },
    }), 409);
    await otherWorkshop.reload();
    await otherWorkshop.getByRole("button", { name: "In meine Werkstatt übernehmen" }).click();
    await otherWorkshop.getByText("Übernommen von schule.theadoc").waitFor();
    await ready(otherWorkshop);
    await otherWorkshop.getByRole("button", { name: "Veröffentlichen", exact: true }).click();
    const link = otherWorkshop.getByRole("link", { name: "Übung öffnen" });
    await link.waitFor();
    const copied = await link.getAttribute("href");
    assert.notEqual(copied, share);
    await response(workshop.request.delete(endpoint + "/catalog", { headers: origin }), 204);
    await response(fetch(url), 404);
    await response(fetch(copied), 200);
    await demo.close();
  });

  await t.test("settings, Lehrplanthemen and catalog listing in the workshop", async () => {
    const saved = () => workshop.waitForResponse(r => r.url().endsWith("/api/profile") && r.request().method() === "PUT" && r.ok());
    await workshop.getByRole("link", { name: "Einstellungen" }).click();
    await workshop.getByLabel("Öffentlicher Name").fill("Frau Beispiel");
    let done = saved();
    await workshop.getByRole("button", { name: "Namen speichern" }).click();
    await done;
    // Only Physik stays among Meine Kerncurricula.
    for (const option of await workshop.locator("label.check").all()) {
      await option.getByRole("checkbox").setChecked(/Physik/.test(await option.textContent()));
    }
    done = saved();
    await workshop.getByRole("button", { name: "Auswahl speichern" }).click();
    await done;

    // The draft still sits on a Mathematik entry, outside Meine Kerncurricula.
    await workshop.locator(".draft", { hasText: "Brüche vergleichen" }).click();
    await ready(workshop);
    const chip = workshop.locator(".chip", { hasText: "Mathematik" });
    await chip.getByText("anderes Kerncurriculum").waitFor();
    await workshop.getByText("Themen zuordnen", { exact: true }).click();
    await workshop.getByRole("tab", { name: "Mathematik" }).waitFor();
    await chip.getByRole("button", { name: /entfernen$/ }).click();
    await workshop.getByText("Lehrplanthemen gespeichert.", { exact: true }).waitFor();
    await workshop.getByRole("tab", { name: "Mathematik" }).waitFor({ state: "detached" });
    await workshop.getByRole("button", { name: "Weitere …" }).click();
    await workshop.getByRole("button", { name: /Niedersachsen · Mathematik/ }).waitFor();
    await workshop.getByRole("button", { name: /Berlin-Brandenburg · Mathematik/ }).waitFor();

    await workshop.getByLabel("Themen suchen").fill("Dauermagnete");
    await workshop.locator(".picker input[type=checkbox]:visible").first().check();
    await eventually(async () => assert.match(await workshop.locator(".draft-head .tags").textContent(), /^Physik · 5\/6/));
    await eventually(async () => assert.match(await workshop.locator(".draft[aria-current]").textContent(), /Physik · 5\/6/));

    // The stored name is used without typing it again.
    await workshop.getByText("Erscheint unter deinem Namen „Frau Beispiel“", { exact: false }).waitFor();
    await workshop.getByLabel(/Andere Lehrkräfte dürfen/).check();
    await workshop.getByRole("button", { name: "Im Katalog veröffentlichen" }).click();
    await workshop.getByText("Im Katalog veröffentlicht.", { exact: true }).waitFor();
    const entry = await workshop.getByRole("link", { name: "Eintrag ansehen" }).getAttribute("href");
    const listing = await browser.newPage();
    await listing.goto(teacher + entry);
    await listing.getByText("Frau Beispiel", { exact: false }).first().waitFor();
    await listing.close();
  });

  await t.test("disable public revision URLs and revoke connector access", async () => {
    await workshop.getByRole("button", { name: "Link deaktivieren" }).click();
    await workshop.getByText("Der Link ist deaktiviert.", { exact: true }).waitFor();
    assert.equal((await pupil.reload()).status(), 410);
    await pupil.getByRole("heading", { name: "Übung nicht verfügbar" }).waitFor();
    for (const frame of [firstFrame, editedFrame]) await response(fetch(lesson + frame), 410);
    assert.ok(traffic.length > 0);
    for (const request of traffic) {
      assert.equal(new URL(request.url).origin, lesson, JSON.stringify(request));
      assert.equal(request.method, "GET");
      assert.equal(request.body, null);
      assert.match(new URL(request.url).pathname, /^\/(?:l\/|player\.(?:js|css)$)/);
    }
    assert.equal((await workshop.request.delete(teacher + "/api/oauth/connections/" + client.client_id, { headers: origin })).status(), 204);
    await response(rpc(access, "tools/list"), 401);
    await response(fetch(teacher + "/oauth/token", {
      method: "POST",
      body: new URLSearchParams({ client_id: client.client_id, grant_type: "refresh_token", refresh_token: refresh }),
    }), 400);
    await response(rpc(otherAccess, "tools/list"), 200);
  });

  await t.test("start a draft from a curriculum leaf in the empty workshop", async () => {
    await workshop.goto(teacher + "/workshop");
    const browser = workshop.getByRole("region", { name: "Entwurf aus dem Lehrplan anlegen" });
    await browser.getByText(/Niedersachsen · Physik/).click();
    await browser.getByText("Doppelschuljahrgang 5/6", { exact: true }).click();
    await browser.getByText("Dauermagnete", { exact: true }).click();
    const leaf = "beschreiben das Modell der Elementarmagnete";
    await browser.getByText(leaf, { exact: true }).click();
    const title = browser.getByRole("textbox", { name: "Titel", exact: true });
    assert.equal(await title.inputValue(), "");
    await title.fill("Wie entsteht ein Magnet?");
    await browser.getByRole("button", { name: "Entwurf anlegen" }).click();
    await workshop.getByRole("heading", { name: "Wie entsteht ein Magnet?" }).waitFor();
    await workshop.reload();
    await workshop.locator(".chip").getByText("Physik · 5/6 · " + leaf, { exact: true }).waitFor();
  });
});
