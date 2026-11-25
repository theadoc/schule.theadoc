import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { setImmediate } from "node:timers/promises";
import { runInNewContext } from "node:vm";

const script = file => readFileSync(new URL("../web/" + file, import.meta.url), "utf8");
const playerJs = script("player.js");
const frameJs = script("frame.js");
const workerJs = script("worker.js");
const lesson = "https://lessons.example.test";
const exercise = `
const saved = thia.load();
function show(value) {
  thia.set("feedback", {text: value === "1/2" ? "Richtig!" : "Versuch es noch einmal."});
}
if (saved) {
  thia.set("antwort", {value: saved.antwort});
  show(saved.antwort);
}
thia.on("frage", "submit", async () => {
  const {value} = await thia.read("antwort");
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
  const iframe = { contentWindow: frameWindow, hidden: true };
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
  const exerciseRoot = { querySelectorAll: () => [form, answer, feedback], contains: () => true };
  const document = {
    ...events(),
    getElementById: id => id === "thia-exercise" ? exerciseRoot : { hidden: true },
    head: { append() {} },
    body: {},
    createElement: () => ({}),
  };

  // Browser APIs are modelled here so the real player, frame and worker scripts run
  // together on machines where test processes cannot open browser or TCP sockets.
  class ScriptBlob {
    constructor(parts) { this.source = parts.join(""); }
  }
  class ScriptWorker {
    constructor(blob) {
      const inbound = events();
      const outbound = events();
      this.addEventListener = outbound.addEventListener;
      this.postMessage = data => queueMicrotask(() => inbound.emit("message", { data: structuredClone(data) }));
      runInNewContext(blob.source, {
        ...jsGlobals, ...inbound,
        self: { postMessage: data => queueMicrotask(() => outbound.emit("message", { data: structuredClone(data) })) },
      });
    }
  }
  runInNewContext(frameJs, {
    ...jsGlobals, ...frame, document, parent: parentWindow,
    config: { parent: lesson, css: "", source: exercise, worker: workerJs, nonce: "test", preview: false },
    Blob: ScriptBlob,
    URL: { createObjectURL: blob => blob, revokeObjectURL() {} },
    Worker: ScriptWorker,
    ResizeObserver: class { observe() {} },
  });
  document.emit("DOMContentLoaded");
  return { page, form, answer, feedback, iframe, key };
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
