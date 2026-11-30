"use strict";

const get = id => document.getElementById(id);
let chosen = new URL(location.href).searchParams.get("draft");
let epoch = 0;
let current;
let frame;
let previewVersion;
let timeout;
let previewReady = false;
let busy = false;
const topics = new Map();
let selectedTopics = new Set();

function topicOptions(container, ids, selected, onChange) {
  container.replaceChildren(...ids.map(id => {
    const label = document.createElement("label");
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.value = id;
    checkbox.checked = selected.has(id);
    if (onChange) checkbox.onchange = () => onChange(id, checkbox.checked);
    label.append(checkbox, " " + topics.get(id).path);
    return label;
  }));
}

function renderPicker() {
  const search = get("topic-search").value.trim().toLocaleLowerCase("de");
  const ids = [...topics.keys()].filter(id => selectedTopics.has(id) || topics.get(id).path.toLocaleLowerCase("de").includes(search));
  topicOptions(get("topic-picker"), ids, selectedTopics, (id, checked) => {
    if (checked) selectedTopics.add(id);
    else selectedTopics.delete(id);
  });
}

function includesTopic(entry, topic) {
  while (entry) {
    if (entry === topic) return true;
    entry = topics.get(entry)?.parent;
  }
  return false;
}


async function api(path, method = "GET", data) {
  const response = await fetch(path, {
    method,
    ...(data === undefined ? {} : { headers: { "content-type": "application/json" }, body: JSON.stringify(data) }),
  });
  if (response.status === 401 && method === "GET") {
    location.assign("/login");
    throw new Error("Bitte melde dich erneut an.");
  }
  if (!response.ok) {
    const problem = await response.json().catch(() => ({}));
    throw new Error(problem.error || "Die Anfrage ist fehlgeschlagen.");
  }
  return response.status === 204 ? undefined : response.json();
}

function notice(message) {
  get("notice").textContent = message;
  get("notice").hidden = !message;
}
const showError = error => notice(error.message);

async function copy(text, message) {
  try {
    await navigator.clipboard.writeText(text);
    notice(message);
  } catch {
    notice("Automatisches Kopieren ist hier nicht verfügbar.");
  }
}

function openDraft(id) {
  if (chosen !== id) {
    chosen = id;
    epoch += 1;
    current = undefined;
    get("selected").hidden = true;
    get("frame-slot").replaceChildren();
    frame = undefined;
    previewVersion = undefined;
    clearTimeout(timeout);
  }
  const url = new URL(location.href);
  if (id) url.searchParams.set("draft", id);
  else url.searchParams.delete("draft");
  history.replaceState(null, "", url);
  return refresh();
}

function updateSharing() {
  if (!current) return;
  const { draft, link, curriculum } = current;
  get("list-exercise").disabled = busy || !previewReady || !!draft.diagnostics || !curriculum.placements.length;
  get("withdraw").disabled = busy;
  get("publish").disabled = busy || !previewReady || !!draft.diagnostics || (link?.enabled && link.version === draft.version);
  get("disable").disabled = busy;
  get("publish").textContent = link ? "Erneut veröffentlichen" : "Veröffentlichen";
  get("disable").hidden = !link?.enabled;
  get("link-row").hidden = !link?.enabled;
  if (link?.enabled) get("student-link").href = link.url;
  if (!link) get("link-status").textContent = "Diese Übung ist noch nicht veröffentlicht.";
  else if (!link.enabled) get("link-status").textContent = "Der Link ist deaktiviert.";
  else if (link.version !== draft.version) get("link-status").textContent = "Der Link zeigt die bisherige Veröffentlichung.";
  else get("link-status").textContent = "Der Link zeigt die aktuelle Veröffentlichung.";
}

function startPreview() {
  if (!current) return;
  const { draft, preview, validation } = current;
  const marker = draft.id + ":" + draft.version;
  previewVersion = marker;
  previewReady = false;
  frame = undefined;
  clearTimeout(timeout);
  get("frame-slot").replaceChildren();
  get("preview-again").hidden = !preview;
  if (!preview) {
    get("preview-status").textContent = validation;
    return;
  }
  const element = document.createElement("iframe");
  element.title = "Vorschau: " + draft.title;
  element.setAttribute("sandbox", "allow-scripts allow-forms");
  element.hidden = true;
  frame = element;
  get("preview-status").textContent = draft.diagnostics || "Vorschau wird geladen …";
  get("frame-slot").append(frame);
  frame.src = preview;
  timeout = setTimeout(() => {
    if (frame === element && !previewReady) get("preview-status").textContent = "Vorschau konnte nicht geladen werden.";
  }, 10000);
}

addEventListener("message", ({ source, origin, data }) => {
  if (!frame || source !== frame.contentWindow || origin !== "null" || !data || !current) return;
  const { type, height } = data;
  if (type === "thia:ready") {
    source.postMessage({ type: "thia:init", progress: null }, "*");
  } else if (type === "thia:height" && Number.isFinite(height)) {
    frame.height = String(Math.max(320, Math.min(4000, height + 2)));
  } else if (type === "thia:running") {
    clearTimeout(timeout);
    frame.hidden = false;
    previewReady = !current.draft.diagnostics;
    get("preview-status").textContent = current.draft.diagnostics || "";
    updateSharing();
  } else if (type === "thia:failed") {
    clearTimeout(timeout);
    const { id, version } = current.draft;
    const message = (typeof data.message === "string" && data.message.trim()) ? data.message.slice(0, 500) : "JavaScript-Fehler in der Vorschau.";
    current.draft.diagnostics = message;
    get("preview-status").textContent = message;
    previewReady = false;
    updateSharing();
    api(`/api/drafts/${id}/diagnostics`, "POST", { version, message }).catch(error => {
      if (chosen === id && current?.draft.version === version) showError(error);
    });
  }
});

let refreshSequence = 0;
async function refresh() {
  const call = ++refreshSequence;
  const generation = epoch;
  const list = await api("/api/drafts");
  if (generation !== epoch || call !== refreshSequence) return;
  if (chosen && !list.some(draft => draft.id === chosen)) return openDraft(null);
  const nav = get("drafts");
  const topic = get("topic-filter").value;
  const visible = topic ? list.filter(draft => draft.placements.some(id => includesTopic(id, topic))) : list;
  const listKey = JSON.stringify(visible.map(draft => [draft.id, draft.title, draft.id === chosen]));
  if (nav.dataset.list !== listKey) {
    nav.dataset.list = listKey;
    nav.replaceChildren(...visible.map(draft => {
      const item = document.createElement("button");
      item.type = "button";
      item.className = "draft";
      item.textContent = draft.title;
      if (draft.id === chosen) item.setAttribute("aria-current", "true");
      item.onclick = () => openDraft(draft.id).catch(showError);
      return item;
    }));
  }
  get("empty").hidden = !!chosen;
  if (!chosen) return;
  const detail = await api("/api/drafts/" + chosen);
  if (generation !== epoch || call !== refreshSequence) return;
  const { draft } = detail;
  const fresh = !current || current.draft.id !== draft.id;
  // Preserve an unsaved brief while polling.
  const input = get("brief").elements.brief;
  if (fresh || input.value === current.draft.brief) input.value = draft.brief;
  if (current?.draft.version === draft.version && !draft.diagnostics) draft.diagnostics = current.draft.diagnostics;
  const { curriculum } = detail;
  if (fresh) {
    get("topic-search").value = "";
    get("catalog-publish").reset();
  }
  if (fresh || JSON.stringify(curriculum.placements) !== JSON.stringify(current.curriculum.placements)) {
    selectedTopics = new Set(curriculum.placements);
    renderPicker();
    const visibleTopics = fresh ? selectedTopics : new Set([...get("catalog-topics").querySelectorAll(":checked")].map(input => input.value));
    topicOptions(get("catalog-topics"), curriculum.placements, visibleTopics);
  }
  get("catalog-actions").hidden = !curriculum.listing;
  if (curriculum.listing) get("catalog-link").href = "/catalog/" + curriculum.listing;
  get("source-byline").hidden = !curriculum.source;
  get("source-byline").textContent = curriculum.source ? "Übernommen von " + curriculum.source : "";
  current = detail;
  get("selected").hidden = false;
  get("title").textContent = draft.title;
  if (previewVersion !== draft.id + ":" + draft.version) startPreview();
  if (draft.diagnostics) get("preview-status").textContent = draft.diagnostics;
  updateSharing();
}

async function mutate(action, confirmation) {
  if (busy) return;
  busy = true;
  updateSharing();
  try {
    await action();
    await refresh();
    notice(confirmation);
  } catch (error) {
    showError(error);
  } finally {
    busy = false;
    updateSharing();
  }
}

get("create").onsubmit = event => {
  event.preventDefault();
  const form = event.currentTarget;
  const data = Object.fromEntries(new FormData(form));
  mutate(async () => {
    const draft = await api("/api/drafts", "POST", data);
    form.reset();
    get("new-draft").open = false;
    await openDraft(draft.id);
  }, "Entwurf angelegt.");
};
get("brief").onsubmit = event => {
  event.preventDefault();
  const { id } = current.draft;
  const data = Object.fromEntries(new FormData(event.currentTarget));
  mutate(() => api(`/api/drafts/${id}/brief`, "PUT", data), "Auftrag gespeichert.");
};
get("publish").onclick = () => {
  const { id, version } = current.draft;
  mutate(() => api(`/api/drafts/${id}/publish`, "POST", { version }), "Übung veröffentlicht.");
};
get("disable").onclick = () => {
  const { id } = current.draft;
  mutate(() => api(`/api/drafts/${id}/disable`, "POST"), "Link deaktiviert.");
};
get("preview-again").onclick = async () => {
  const requested = chosen;
  try {
    await refresh();
    if (chosen === requested) {
      startPreview();
      updateSharing();
    }
  } catch (error) {
    showError(error);
  }
};
get("copy-link").onclick = () => copy(current.link.url, "Link kopiert.");
get("copy-prompt").onclick = () => {
  const { id, title, brief } = current.draft;
  copy(`Bearbeite meinen Thia-Entwurf „${title}“ (${id}) über den Connector. Auftrag: ${brief}`, "Auftrag kopiert.");
};
get("copy-endpoint").onclick = () => copy(get("endpoint").value, "Adresse kopiert.");

async function connections() {
  const list = await api("/api/oauth/connections");
  get("connections").replaceChildren(...list.map(({ id, name }) => {
    const row = document.createElement("p");
    const button = document.createElement("button");
    button.className = "quiet";
    button.type = "button";
    button.textContent = "Trennen";
    button.onclick = async () => {
      try {
        await api("/api/oauth/connections/" + id, "DELETE");
        await connections();
        notice("Verbindung getrennt.");
      } catch (error) {
        showError(error);
      }
    };
    row.append(name + " ", button);
    return row;
  }));
}

api("/api/connector").then(({ url }) => { get("endpoint").value = url; }).catch(showError);
connections().catch(showError);
get("topic-search").oninput = renderPicker;
get("topic-filter").onchange = () => refresh().catch(showError);
get("placements").onsubmit = event => {
  event.preventDefault();
  mutate(() => api(`/api/drafts/${chosen}/placements`, "PUT", { entries: [...selectedTopics] }), "Lehrplanthemen gespeichert.");
};
get("catalog-publish").onsubmit = event => {
  event.preventDefault();
  const { id, version } = current.draft;
  const entries = [...get("catalog-topics").querySelectorAll(":checked")].map(input => input.value);
  const { byline, consent } = event.currentTarget.elements;
  mutate(() => api(`/api/drafts/${id}/catalog`, "POST", { version, entries, byline: byline.value, consent: consent.checked }), "Im Katalog veröffentlicht.");
};
get("withdraw").onclick = () => mutate(() => api(`/api/drafts/${chosen}/catalog`, "DELETE"), "Eintrag zurückgezogen.");

api("/api/curriculum").then(({ label, entries }) => {
  get("curriculum-label").textContent = label;
  for (const entry of entries) {
    const parent = topics.get(entry.parent);
    const path = parent ? parent.path + " › " + entry.label : entry.label;
    topics.set(entry.id, { parent: entry.parent, path });
    get("topic-filter").add(new Option(path, entry.id));
  }
  return refresh();
}).catch(showError);
setInterval(() => { if (topics.size && !busy && !document.hidden) refresh().catch(showError); }, 2500);
