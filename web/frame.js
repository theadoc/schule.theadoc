document.addEventListener("DOMContentLoaded", () => {
  const exercise = document.getElementById("thia-exercise");
  const send = (type, data = {}) => parent.postMessage({ type, ...data }, config.parent);
  const style = document.createElement("style");
  style.nonce = config.nonce;
  style.textContent = config.css;
  document.head.append(style);

  const elements = new Map(Array.from(exercise.querySelectorAll("[id]"), node => [node.id, node]));
  const requireElement = id => {
    const entry = elements.get(id);
    if (!entry || !exercise.contains(entry)) throw new Error(`Element „${id}“ fehlt.`);
    return entry;
  };
  const snapshot = node => ({
    value: typeof node.value === "string" ? node.value : "",
    checked: node.checked === true,
  });
  const events = new Set(["click", "input", "change", "submit"]);
  const bindings = new Map();
  const safeSet = (node, patch) => {
    if (typeof patch.text === "string") node.textContent = patch.text;
    if (typeof patch.value === "string" && "value" in node) node.value = patch.value;
    if (typeof patch.checked === "boolean" && "checked" in node) node.checked = patch.checked;
    if (typeof patch.disabled === "boolean" && "disabled" in node) node.disabled = patch.disabled;
    if (typeof patch.hidden === "boolean") node.hidden = patch.hidden;
  };

  let height = 0;
  new ResizeObserver(() => {
    const next = Math.ceil(document.body.getBoundingClientRect().height);
    if (next > 0 && height !== next) {
      height = next;
      send("thia:height", { height });
    }
  }).observe(document.body);

  function fail(message) {
    document.getElementById("thia-error").hidden = false;
    // Runtime errors can contain learner input. Only workshop previews send details.
    send("thia:failed", config.preview ? { message: String(message).slice(0, 500) } : {});
  }

  document.addEventListener("submit", event => event.preventDefault(), true);
  if (config.chat) {
    // A chat host may sandbox its view without allow-forms. This frame inherits
    // that, and the browser then drops submissions before any submit event.
    // Dispatch the event ourselves for submit buttons and Enter in a field.
    const submit = (form, submitter) => {
      if (form.reportValidity()) {
        form.dispatchEvent(new SubmitEvent("submit", { bubbles: true, cancelable: true, submitter }));
      }
    };
    document.addEventListener("click", event => {
      const button = event.target.closest?.("button, input");
      if (!button?.form || !["submit", "image"].includes(button.type)) return;
      event.preventDefault();
      submit(button.form, button);
    }, true);
    document.addEventListener("keydown", event => {
      const field = event.target;
      if (event.key !== "Enter" || !(field instanceof HTMLInputElement) || !field.form) return;
      event.preventDefault();
      submit(field.form, field.form.querySelector("button:not([type]), button[type=submit], input[type=submit]"));
    }, true);
  }
  const start = event => {
    if (event.source !== parent || event.origin !== config.parent || event.data?.type !== "thia:init") return;
    removeEventListener("message", start);
    const resource = URL.createObjectURL(new Blob([
      config.worker, "\nfunction runExercise(thia) {\n", config.source, "\n}\n",
    ], { type: "text/javascript" }));
    let worker;
    try {
      worker = new Worker(resource);
    } catch (error) {
      URL.revokeObjectURL(resource);
      fail(error.message);
      return;
    }
    const deadline = setTimeout(() => {
      worker.terminate();
      URL.revokeObjectURL(resource);
      fail("Das Skript reagiert beim Start nicht.");
    }, 5000);
    worker.addEventListener("error", event => {
      clearTimeout(deadline);
      URL.revokeObjectURL(resource);
      fail(event.message || "JavaScript-Fehler");
    });
    worker.addEventListener("message", ({ data }) => {
      if (!data || typeof data !== "object") return;
      try {
        switch (data.type) {
          case "ready":
            clearTimeout(deadline);
            URL.revokeObjectURL(resource);
            send("thia:running");
            break;
          case "failed":
            clearTimeout(deadline);
            URL.revokeObjectURL(resource);
            fail(data.message);
            break;
          case "save":
            if (typeof data.json === "string" && new TextEncoder().encode(data.json).length <= 16384) {
              send("thia:save", { json: data.json });
            }
            break;
          case "set":
            safeSet(requireElement(data.id), data.patch);
            break;
          case "read":
            worker.postMessage({ type: "value", request: data.request, value: snapshot(requireElement(data.id)) });
            break;
          case "on": {
            const node = requireElement(data.id);
            if (!events.has(data.event)) throw new Error("Unbekanntes Ereignis.");
            const key = JSON.stringify([data.id, data.event]);
            if (bindings.has(key)) break;
            // Use one DOM listener per pair, even if the worker updates the handler.
            bindings.set(key, true);
            node.addEventListener(data.event, () => worker.postMessage({
              type: "event", id: data.id, event: data.event, value: snapshot(node),
            }));
            break;
          }
        }
      } catch (error) {
        if (data.type === "read") {
          worker.postMessage({ type: "value", request: data.request, error: error.message });
        } else {
          fail(error.message);
        }
      }
    });
    worker.postMessage({ type: "init", progress: event.data.progress });
  };
  addEventListener("message", start);
  send("thia:ready");
});
