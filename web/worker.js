"use strict";

(() => {
  const handlers = new Map();
  const pending = new Map();
  const send = self.postMessage.bind(self);
  const showError = error => send({ type: "failed", message: String(error?.message ?? error).slice(0, 500) });
  let current = null;
  let counter = 0;
  let started = false;
  const key = (id, event) => JSON.stringify([id, event]);
  const thia = Object.freeze({
    on(id, event, handler) {
      if (typeof handler !== "function") throw new TypeError("Ein Ereignis braucht eine Funktion.");
      handlers.set(key(id, event), handler);
      send({ type: "on", id, event });
    },
    set(id, patch) {
      send({ type: "set", id, patch });
    },
    read(id) {
      return new Promise((resolve, reject) => {
        const request = ++counter;
        pending.set(request, { resolve, reject });
        send({ type: "read", id, request });
      });
    },
    load() {
      return current;
    },
    save(value) {
      const json = JSON.stringify(value);
      if (typeof json !== "string" || new TextEncoder().encode(json).length > 16384) {
        throw new Error("Der Fortschritt muss als JSON in 16 KiB passen.");
      }
      current = value;
      send({ type: "save", json });
    },
  });
  addEventListener("unhandledrejection", event => showError(event.reason));
  addEventListener("message", async ({ data }) => {
    try {
      if (data.type === "init" && !started) {
        started = true;
        current = data.progress ?? null;
        runExercise(thia);
        send({ type: "ready" });
      } else if (data.type === "event") {
        await handlers.get(key(data.id, data.event))?.(data.value);
      } else if (data.type === "value") {
        const request = pending.get(data.request);
        pending.delete(data.request);
        if (data.error) request?.reject(new Error(data.error));
        else request?.resolve(data.value);
      }
    } catch (error) {
      showError(error);
    }
  });
})();
