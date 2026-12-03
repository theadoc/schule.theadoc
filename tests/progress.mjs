import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { createContext, runInContext, runInNewContext } from "node:vm";

const script = file => readFileSync(new URL("../web/" + file, import.meta.url), "utf8");
const playerJs = script("player.js");
const frameJs = script("frame.js");
const lesson = "https://lessons.example.test";
const exercise = `
const $ = id => document.getElementById(id);
const saved = thia.load();
function show(value) {
  $("feedback").textContent = value === "1/2" ? "Richtig!" : "Versuch es noch einmal.";
}
if (saved) {
  $("antwort").value = saved.antwort;
  show(saved.antwort);
}
$("frage").addEventListener("submit", () => {
  const value = $("antwort").value;
  show(value);
  thia.save({antwort: value});
});
`;

function events() {
  const handlers = new Map();
  return {
    addEventListener(type, handle) {
      const list = handlers.get(type) || new Set();
      handlers.set(type, list.add(handle));
    },
    removeEventListener(type, handle) {
      handlers.get(type)?.delete(handle);
    },
    emit(type, event) {
      for (const handler of handlers.get(type) || []) handler(event);
    },
  };
}

function open(storage, progressVersion) {
  const jsGlobals = {
    TextEncoder,
    setTimeout: () => 1,
    clearTimeout: () => {},
    fetch() { assert.fail("Lernfortschritt darf keine Anfrage auslösen."); },
  };
  const page = events();
  const frame = events();
  const status = { hidden: false };
  const key = "thia:lesson:brueche:" + progressVersion;
  const frameWindow = {
    postMessage(data, target) {
      assert.equal(target, "*");
      queueMicrotask(() => frame.emit("message", { source: parentWindow, origin: lesson, data: structuredClone(data) }));
    },
  };
  const parentWindow = {
    postMessage(data, target) {
      assert.equal(target, lesson);
      queueMicrotask(() => page.emit("message", { source: frameWindow, origin: "null", data: structuredClone(data) }));
    },
  };
  const iframe = { contentWindow: frameWindow, hidden: true, removed: false, remove() { this.removed = true; }, ...events() };
  const player = { dataset: { frame: "/l/brueche/rev/frame", progress: key } };
  runInNewContext(playerJs, {
    ...jsGlobals, ...page,
    document: { querySelector: selector => ({ "[data-frame]": player, "#activity": iframe, "#status": status })[selector] },
    localStorage: {
      getItem: key => storage.get(key) ?? null,
      setItem: (key, value) => storage.set(key, value),
    },
  });

  const form = { id: "frage", ...events() };
  const answer = { id: "antwort", value: "" };
  const feedback = { id: "feedback", textContent: "" };
  const elements = { frage: form, antwort: answer, feedback, "thia-error": { hidden: true } };
  // Browser APIs are modelled here so the real player and frame scripts and the
  // exercise run together on machines where tests cannot open browsers or sockets.
  const frameGlobals = createContext({
    ...jsGlobals, ...frame, parent: parentWindow,
    config: { parent: lesson, css: "", source: exercise, assets: {}, nonce: "test", preview: false },
    ResizeObserver: class { observe() {} },
  });
  frameGlobals.window = frameGlobals;
  const document = {
    ...events(),
    getElementById: id => elements[id] ?? null,
    head: { append() {} },
    body: {
      // Inserting the exercise module runs it.
      append(node) { if (node.type === "module") runInContext(node.textContent, frameGlobals); },
    },
    createElement: () => ({}),
  };
  frameGlobals.document = document;
  runInContext(frameJs, frameGlobals);
  document.emit("DOMContentLoaded");
  return { page, form, answer, feedback, iframe, key, status };
}

test("answer and feedback survive player reload only in compatible local storage", async () => {
  const storage = new Map();
  let player = open(storage, 1);
  await setImmediate();
  assert.equal(player.iframe.hidden, false);

  // An unrelated window cannot write the lesson key.
  player.page.emit("message", { source: {}, origin: "null", data: { type: "thia:save", json: "{}" } });
  assert.equal(storage.size, 0);
  player.answer.value = "1/4";
  player.form.emit("submit");
  await setImmediate();
  assert.equal(player.feedback.textContent, "Versuch es noch einmal.");
  player.answer.value = "1/2";
  player.form.emit("submit");
  await setImmediate();
  assert.equal(player.feedback.textContent, "Richtig!");
  assert.equal(storage.get(player.key), '{"antwort":"1/2"}');

  player = open(storage, 1);
  await setImmediate();
  assert.equal(player.answer.value, "1/2");
  assert.equal(player.feedback.textContent, "Richtig!");
  const incompatible = open(storage, 2);
  const fresh = open(new Map(), 1);
  await setImmediate();
  assert.equal(incompatible.answer.value, "");
  assert.equal(fresh.answer.value, "");
});

test("an exercise that navigates its frame away is removed", async () => {
  const player = open(new Map(), 1);
  await setImmediate();
  player.iframe.emit("load");
  assert.equal(player.iframe.removed, false);
  player.iframe.emit("load");
  assert.equal(player.iframe.removed, true);
  assert.match(player.status.textContent, /Seite zu verlassen/);
});
