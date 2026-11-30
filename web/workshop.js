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
// Chosen curriculum entries mapped to how closely the exercise fits them (1–3).
let selectedTopics = new Map();
const RELEVANCE = [[3, "Kernthema"], [2, "Passt dazu"], [1, "Am Rande"]];
const DEFAULT_RELEVANCE = 2;
let pendingSaves = 0;

// Curriculum reference data: editions (one per subject) and their topic trees.
const editions = new Map();
const topics = new Map();

function element(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

const gradeShort = label => label.replace(/^Doppelschuljahrgang\s*/, "");
const rootOf = id => {
  while (topics.get(id).parent) id = topics.get(id).parent;
  return id;
};
const subjectOf = id => editions.get(topics.get(id).edition).subject;
/** "Physik · 5/6 · Dauermagnete" — subject and grade give context to a leaf label. */
function topicName(id) {
  const topic = topics.get(id);
  const root = rootOf(id);
  const parts = [subjectOf(id), gradeShort(topics.get(root).label)];
  if (root !== id) parts.push(topic.label);
  return parts.join(" · ");
}
/** True if an entry lies within a scope: an edition id, an entry id, or "" for everything. */
function within(entry, scope) {
  if (!scope) return true;
  for (let id = entry; id; id = topics.get(id)?.parent) {
    if (id === scope || topics.get(id)?.edition === scope) return true;
  }
  return false;
}
const ordered = ids => [...topics.keys()].filter(id => ids.has(id));

function loadCurriculum({ curricula, entries, public: counts }) {
  for (const edition of curricula) editions.set(edition.id, { ...edition, roots: [], count: counts[edition.id] || 0 });
  for (const entry of entries) {
    const parent = topics.get(entry.parent);
    topics.set(entry.id, {
      ...entry,
      path: (parent ? parent.path : editions.get(entry.edition).subject) + " › " + entry.label,
      children: [],
      count: counts[entry.id] || 0,
    });
    if (parent) parent.children.push(entry.id);
    else editions.get(entry.edition).roots.push(entry.id);
  }
  buildFilter();
  buildPicker();
}

// Sidebar filter: subject → Doppeljahrgang → Themenbereich, each step optional.
const filter = { subject: "", grade: "", topic: "" };
const filterScope = () => filter.topic || filter.grade || filter.subject;

function segments(container, options, value, onPick) {
  container.replaceChildren(...options.map(([id, label]) => {
    const button = element("button", { type: "button", className: "segment", value: id, textContent: label });
    button.setAttribute("aria-pressed", String(id === value));
    button.onclick = () => onPick(id);
    return button;
  }));
}

function buildFilter() {
  segments(get("subject-filter"), [["", "Alle"], ...[...editions.values()].map(e => [e.id, e.subject])], filter.subject, id => {
    Object.assign(filter, { subject: id, grade: "", topic: "" });
    buildFilter();
    refresh().catch(showError);
  });
  const grades = get("grade-filter");
  grades.hidden = !filter.subject;
  if (filter.subject) {
    const roots = editions.get(filter.subject).roots;
    segments(grades, [["", "Alle"], ...roots.map(id => [id, gradeShort(topics.get(id).label)])], filter.grade, id => {
      Object.assign(filter, { grade: id, topic: "" });
      buildFilter();
      refresh().catch(showError);
    });
  }
  const select = get("topic-filter");
  select.hidden = !filter.grade;
  if (filter.grade) {
    select.replaceChildren(
      new Option("Alle Themenbereiche", ""),
      ...topics.get(filter.grade).children.map(id => new Option(topics.get(id).label, id)),
    );
    select.value = filter.topic;
  }
}

get("topic-filter").onchange = event => {
  filter.topic = event.currentTarget.value;
  refresh().catch(showError);
};

// Topic picker: one tab per curriculum, a searchable tree inside each.
const pickerNodes = new Map();
const panels = new Map();
let activeEdition;

function buildPicker() {
  const branch = ids => element("ul", { role: "group" }, ...ids.map(id => {
    const topic = topics.get(id);
    const text = element("span", { className: "label", textContent: topic.label });
    const parts = [text];
    if (topic.count) parts.push(" ", element("span", { className: "count", title: "Öffentliche Übungen im Katalog", textContent: topic.count }));
    let checkbox;
    if (topic.parent) {
      checkbox = element("input", { type: "checkbox", value: id });
      checkbox.setAttribute("aria-label", topic.path);
      checkbox.onchange = () => toggleTopic(id, checkbox.checked);
    }
    const item = element("li", { className: topic.count ? "" : "empty" });
    let details;
    if (topic.children.length) {
      details = element("details", {}, element("summary", {}, ...(checkbox ? [checkbox, " "] : []), ...parts), branch(topic.children));
      item.append(details);
    } else {
      item.append(element("label", {}, checkbox, " ", ...parts));
    }
    pickerNodes.set(id, { item, details, checkbox, text });
    return item;
  }));
  const tabs = [];
  for (const edition of editions.values()) {
    const tab = element("button", { type: "button", className: "tab", id: "tab-" + edition.id },
      element("span", { textContent: edition.subject }), element("span", { className: "count" }));
    tab.setAttribute("role", "tab");
    tab.onclick = () => showEdition(edition.id);
    const panel = element("div", { className: "tab-panel" }, branch(edition.roots));
    panel.setAttribute("role", "tabpanel");
    panel.setAttribute("aria-labelledby", tab.id);
    panels.set(edition.id, { tab, panel });
    tabs.push(tab);
  }
  get("curriculum-tabs").replaceChildren(...tabs);
  get("topic-picker").replaceChildren(...[...panels.values()].map(({ panel }) => panel));
  get("curriculum-tabs").onkeydown = event => {
    const ids = [...editions.keys()];
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    const next = ids[(ids.indexOf(activeEdition) + step + ids.length) % ids.length];
    showEdition(next);
    panels.get(next).tab.focus();
  };
  showEdition(editions.keys().next().value);
  filterPicker();
}

function showEdition(id) {
  activeEdition = id;
  for (const [edition, { tab, panel }] of panels) {
    const active = edition === id;
    tab.setAttribute("aria-selected", String(active));
    tab.tabIndex = active ? 0 : -1;
    panel.hidden = !active;
  }
  const { label, source } = editions.get(id);
  get("curriculum-label").replaceChildren(element("a", { href: source, rel: "noopener", target: "_blank", textContent: label }));
  filterPicker();
}

function filterPicker() {
  const words = get("topic-search").value.trim().toLocaleLowerCase("de").split(/\s+/).filter(Boolean);
  const visible = id => {
    const topic = topics.get(id);
    const node = pickerNodes.get(id);
    const own = words.every(word => topic.path.toLocaleLowerCase("de").includes(word));
    let below = false;
    for (const child of topic.children) below = visible(child) || below;
    node.item.hidden = words.length > 0 && !own && !below;
    // Open branches with matches while searching, otherwise those holding chosen topics.
    if (node.details) node.details.open = words.length ? below : [...selectedTopics.keys()].some(t => t !== id && within(t, id));
    highlight(node.text, topic.label, words);
    return own || below;
  };
  const hits = new Map();
  for (const [id, edition] of editions) hits.set(id, edition.roots.map(visible).some(Boolean));
  // While searching, jump to a curriculum that has matches.
  if (words.length && !hits.get(activeEdition)) {
    const other = [...hits].find(([, hit]) => hit);
    if (other) return showEdition(other[0]);
  }
  for (const [id, { tab }] of panels) tab.classList.toggle("muted", words.length > 0 && !hits.get(id));
  get("topic-none").hidden = hits.get(activeEdition);
}

function highlight(target, label, words) {
  const lower = label.toLocaleLowerCase("de");
  const marks = [];
  for (const word of words) {
    for (let at = lower.indexOf(word); at >= 0; at = lower.indexOf(word, at + word.length)) marks.push([at, at + word.length]);
  }
  marks.sort((a, b) => a[0] - b[0]);
  const parts = [];
  let done = 0;
  for (const [from, to] of marks) {
    if (to <= done) continue;
    const start = Math.max(from, done);
    parts.push(label.slice(done, start), element("mark", { textContent: label.slice(start, to) }));
    done = to;
  }
  parts.push(label.slice(done));
  target.replaceChildren(...parts);
}

/** Subject tags plus "5/6 · Themenbereich" tags for a draft's placements. */
function placementTags(ids) {
  const tags = new Map();
  for (const id of ordered(new Set(ids))) {
    const subject = subjectOf(id);
    if (!tags.has(subject)) tags.set(subject, element("span", { className: "tag subject", textContent: subject }));
    tags.get(subject).dataset.subject = subject;
    let chain = [];
    for (let at = id; at; at = topics.get(at).parent) chain.unshift(at);
    const text = chain.slice(0, 2).map((at, i) => i ? topics.get(at).label : gradeShort(topics.get(at).label)).join(" · ");
    if (!tags.has(text)) tags.set(text, element("span", { className: "tag", textContent: text, title: topics.get(id).path }));
  }
  return [...tags.values()];
}

function syncPicker() {
  for (const [id, { checkbox }] of pickerNodes) if (checkbox) checkbox.checked = selectedTopics.has(id);
  for (const [id, { tab }] of panels) {
    const count = [...selectedTopics.keys()].filter(topic => within(topic, id)).length;
    tab.lastChild.textContent = count || "";
    tab.lastChild.hidden = !count;
  }
  const chosenTopics = ordered(selectedTopics);
  get("topic-chips").replaceChildren(...(chosenTopics.length ? chosenTopics.map(id => {
    const fit = element("select", { title: "Wie genau passt die Übung zu diesem Thema?" },
      ...RELEVANCE.map(([level, label]) => new Option(label, level, false, level === selectedTopics.get(id))));
    fit.setAttribute("aria-label", "Passung zu " + topicName(id));
    fit.onchange = () => setRelevance(id, Number(fit.value));
    const remove = element("button", { type: "button", className: "remove", textContent: "×" });
    remove.setAttribute("aria-label", topicName(id) + " entfernen");
    remove.onclick = () => toggleTopic(id, false);
    const chip = element("span", { className: "chip" }, element("span", { title: topics.get(id).path, textContent: topicName(id) }), fit, remove);
    chip.dataset.subject = subjectOf(id);
    return chip;
  }) : [element("span", { className: "hint", textContent: "Noch keine Lehrplanthemen zugeordnet." })]));
  get("draft-tags").replaceChildren(...placementTags(chosenTopics));
  get("catalog-needs-topics").hidden = chosenTopics.length > 0;
  get("catalog-publish").hidden = !chosenTopics.length;
}

let saving = Promise.resolve();
function toggleTopic(id, checked) {
  if (checked) selectedTopics.set(id, selectedTopics.get(id) ?? DEFAULT_RELEVANCE);
  else selectedTopics.delete(id);
  savePlacements();
}
function setRelevance(id, level) {
  selectedTopics.set(id, level);
  savePlacements();
}
function savePlacements() {
  syncPicker();
  const draft = chosen;
  const placements = [...selectedTopics].map(([entry, relevance]) => ({ entry, relevance }));
  pendingSaves += 1;
  saving = saving
    .then(() => api(`/api/drafts/${draft}/placements`, "PUT", { placements }))
    .then(() => { if (chosen === draft) notice("Lehrplanthemen gespeichert."); })
    .catch(showError)
    .finally(() => { pendingSaves -= 1; if (!pendingSaves) refresh().catch(showError); });
}

function topicOptions(container, ids, selected) {
  container.replaceChildren(...ordered(new Set(ids)).map(id => {
    const checkbox = element("input", { type: "checkbox", value: id, checked: selected.has(id) });
    return element("label", { className: "check", title: topics.get(id).path }, checkbox, " " + topicName(id));
  }));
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
  const scope = filterScope();
  const visible = scope ? list.filter(draft => draft.placements.some(id => topics.has(id) && within(id, scope))) : list;
  const listKey = JSON.stringify(visible.map(draft => [draft.id, draft.title, draft.placements, draft.id === chosen]));
  if (nav.dataset.list !== listKey) {
    nav.dataset.list = listKey;
    nav.replaceChildren(...visible.map(draft => {
      const known = draft.placements.filter(id => topics.has(id));
      const subjects = [...new Set(known.map(subjectOf))];
      const grades = [...new Set(known.map(id => gradeShort(topics.get(rootOf(id)).label)))];
      const meta = subjects.length ? subjects.join(", ") + " · " + grades.join(", ") : "Ohne Lehrplanthema";
      const item = element("button", { type: "button", className: "draft" },
        element("span", { className: "draft-title", textContent: draft.title }),
        element("span", { className: "draft-meta", textContent: meta }));
      if (subjects.length === 1) item.dataset.subject = subjects[0];
      if (draft.id === chosen) item.setAttribute("aria-current", "true");
      item.onclick = () => openDraft(draft.id).catch(showError);
      return item;
    }));
  }
  get("drafts-empty").hidden = visible.length > 0;
  get("drafts-empty").textContent = list.length ? "Keine Entwürfe zu diesem Filter." : "Noch keine Entwürfe.";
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
    get("topic-editor").open = !curriculum.placements.length;
    get("catalog-publish").reset();
  }
  const placed = c => JSON.stringify([c.placements, c.relevance]);
  if (fresh || (!pendingSaves && placed(curriculum) !== placed(current.curriculum))) {
    selectedTopics = new Map(curriculum.placements.map(id => [id, curriculum.relevance[id] ?? DEFAULT_RELEVANCE]));
    syncPicker();
    const visibleTopics = fresh ? new Set(curriculum.placements) : new Set([...get("catalog-topics").querySelectorAll(":checked")].map(input => input.value));
    topicOptions(get("catalog-topics"), curriculum.placements, visibleTopics);
    if (fresh) {
      const first = curriculum.placements.find(id => topics.has(id));
      showEdition(first ? topics.get(first).edition : editions.keys().next().value);
    }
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
get("topic-search").oninput = filterPicker;
get("catalog-publish").onsubmit = event => {
  event.preventDefault();
  const { id, version } = current.draft;
  const entries = [...get("catalog-topics").querySelectorAll(":checked")].map(input => input.value);
  const { byline, consent } = event.currentTarget.elements;
  mutate(() => api(`/api/drafts/${id}/catalog`, "POST", { version, entries, byline: byline.value, consent: consent.checked }), "Im Katalog veröffentlicht.");
};
get("withdraw").onclick = () => mutate(() => api(`/api/drafts/${chosen}/catalog`, "DELETE"), "Eintrag zurückgezogen.");

api("/api/curriculum").then(curriculum => {
  loadCurriculum(curriculum);
  return refresh();
}).catch(showError);
setInterval(() => { if (topics.size && !busy && !document.hidden) refresh().catch(showError); }, 2500);
