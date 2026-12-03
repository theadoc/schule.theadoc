"use strict";

const player = document.querySelector("[data-frame]");
const frame = document.querySelector("#activity");
const status = document.querySelector("#status");
const key = player.dataset.progress;
let started = false;
let failed = false;
let storageUnavailable = false;
const timeout = setTimeout(unavailable, 10000);

function unavailable() {
  failed = true;
  status.hidden = false;
  status.textContent = "Die Übung konnte nicht geladen werden. Lade die Seite neu oder frage deine Lehrkraft.";
}

// Only the exercise's own document loads once; a second load means it navigated away.
let loads = 0;
frame.addEventListener("load", () => {
  if (++loads < 2) return;
  clearTimeout(timeout);
  failed = true;
  frame.remove();
  status.hidden = false;
  status.textContent = "Die Übung hat versucht, ihre Seite zu verlassen, und wurde beendet.";
});

function storageNotice() {
  storageUnavailable = true;
  status.hidden = false;
  status.textContent = "Dieses Gerät kann den Fortschritt für diese Übung nicht speichern.";
}

addEventListener("message", event => {
  if (event.source !== frame.contentWindow || event.origin !== "null" || !event.data) return;
  const { type, height, json } = event.data;
  if (type === "thia:ready" && !started) {
    started = true;
    let progress = null;
    try {
      const source = key && localStorage.getItem(key);
      if (source) progress = JSON.parse(source);
    } catch {
      storageNotice();
    }
    frame.contentWindow.postMessage({ type: "thia:init", progress }, "*");
  } else if (type === "thia:running" && !failed) {
    clearTimeout(timeout);
    frame.hidden = false;
    status.hidden = !storageUnavailable;
  } else if (type === "thia:failed") {
    clearTimeout(timeout);
    unavailable();
  } else if (type === "thia:height" && Number.isFinite(height)) {
    frame.height = String(Math.max(320, Math.min(4000, height + 2)));
  } else if (started && type === "thia:save" && typeof json === "string" && new TextEncoder().encode(json).length <= 16384) {
    try {
      JSON.parse(json);
      if (key) localStorage.setItem(key, json);
    } catch {
      storageNotice();
    }
  }
});

addEventListener("pageshow", event => {
  if (event.persisted) location.reload();
});

frame.src = player.dataset.frame;
