// Trusted bootstrap of the exercise frame. It runs before the exercise and
// talks to the embedding page; the exercise itself gets the full DOM.
document.addEventListener("DOMContentLoaded", () => {
  const send = (type, data = {}) => parent.postMessage({ type, ...data }, config.parent);
  const style = document.createElement("style");
  style.nonce = config.nonce;
  style.textContent = config.css;
  document.head.append(style);

  // The CSP blocks every request, but not WebRTC or new windows. Exercises need neither.
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCSessionDescription", "RTCIceCandidate"]) {
    delete window[name];
  }
  window.open = () => {
    throw new Error("Übungen können keine Fenster öffnen.");
  };

  let progress = null;
  Object.defineProperty(window, "thia", {
    value: Object.freeze({
      /** The progress saved on this device, or null. */
      load: () => progress,
      /** Saves JSON-compatible progress (up to 16 KiB) on this device. */
      save(value) {
        const json = JSON.stringify(value);
        if (typeof json !== "string" || new TextEncoder().encode(json).length > 16384) {
          throw new Error("Der Fortschritt muss als JSON in 16 KiB passen.");
        }
        progress = JSON.parse(json);
        send("thia:save", { json });
      },
      /** The data URL of an image from assets/, e.g. for a canvas or three.js texture. */
      asset(path) {
        const url = config.assets[path];
        if (!url) throw new Error(`Bilddatei fehlt: ${path}`);
        return url;
      },
    }),
  });

  let height = 0;
  new ResizeObserver(() => {
    const next = Math.ceil(document.body.getBoundingClientRect().height);
    if (next > 0 && height !== next) {
      height = next;
      send("thia:height", { height });
    }
  }).observe(document.body);

  let failed = false;
  function fail(message) {
    if (failed) return;
    failed = true;
    document.getElementById("thia-error").hidden = false;
    // Runtime errors can contain learner input. Only workshop previews send details.
    send("thia:failed", config.preview ? { message: String(message).slice(0, 500) } : {});
  }
  addEventListener("error", event => {
    if (event.target === window) {
      fail(event.error?.message ?? event.message ?? "JavaScript-Fehler");
    } else if (event.target instanceof HTMLScriptElement) {
      fail("Eine Bibliothek konnte nicht geladen werden.");
    }
  }, true);
  addEventListener("unhandledrejection", event => fail(event.reason?.message ?? event.reason));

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
    progress = event.data.progress ?? null;
    const deadline = setTimeout(() => fail("Das Skript reagiert beim Start nicht."), 5000);
    // The last line of the module runs after the exercise's top-level code and awaits.
    const started = `thia-started-${config.nonce}`;
    Object.defineProperty(window, started, {
      value: () => {
        clearTimeout(deadline);
        if (!failed) send("thia:running");
      },
    });
    const script = document.createElement("script");
    script.type = "module";
    script.nonce = config.nonce;
    script.textContent = `${config.source}\n;globalThis[${JSON.stringify(started)}]();\n`;
    document.body.append(script);
  };
  addEventListener("message", start);
  send("thia:ready");
});
