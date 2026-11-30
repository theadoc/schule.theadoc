// Workshop state. The server is the source of truth: it announces every changed
// draft over /api/events (also edits by the web agent), and the store reloads.
// Only the newest request per resource may land, so answers cannot arrive out
// of order.
import { computed, signal } from "@preact/signals";
import { aborted, api, type CurriculumData, type DraftDetail, type DraftSummary, type Profile } from "./api";
import { Curriculum, DEFAULT_RELEVANCE } from "./curriculum";

export type View = "drafts" | "settings";

const params = new URL(location.href).searchParams;
export const view = signal<View>(params.get("view") === "einstellungen" ? "settings" : "drafts");
export const openId = signal<string | null>(params.get("draft"));
export const curriculum = signal<Curriculum | null>(null);
export const profile = signal<Profile | null>(null);
export const drafts = signal<DraftSummary[] | null>(null);
export const detail = signal<DraftDetail | null>(null);
export const notice = signal("");

/** Shows a message in the status line. */
export const say = (message: string) => { notice.value = message; };
/** Shows an error unless it only means that a newer request replaced this one. */
export const report = (error: unknown) => {
  if (!aborted(error)) say(error instanceof Error ? error.message : String(error));
};

const requests = new Map<string, AbortController>();
/** Cancels the previous request under this key and returns a signal for the next. */
function newest(key: string) {
  requests.get(key)?.abort();
  const controller = new AbortController();
  requests.set(key, controller);
  return controller.signal;
}

export async function loadDrafts() {
  drafts.value = await api<DraftSummary[]>("/api/drafts", "GET", undefined, newest("drafts"));
  const id = openId.value;
  if (id && !drafts.value.some(draft => draft.id === id)) open(null);
}

export async function loadDetail() {
  const id = openId.value;
  if (!id) {
    requests.get("detail")?.abort();
    detail.value = null;
    return;
  }
  const next = await api<DraftDetail>("/api/drafts/" + id, "GET", undefined, newest("detail"));
  if (openId.value === id) detail.value = next;
}

export async function loadProfile() {
  profile.value = await api<Profile>("/api/profile", "GET", undefined, newest("profile"));
}

export const refresh = () => Promise.all([loadDrafts(), loadDetail()]);

function syncUrl(push: boolean) {
  const url = new URL(location.href);
  url.searchParams.delete("draft");
  url.searchParams.delete("view");
  if (view.value === "settings") url.searchParams.set("view", "einstellungen");
  else if (openId.value) url.searchParams.set("draft", openId.value);
  if (push) history.pushState(null, "", url);
  else history.replaceState(null, "", url);
}

export function open(id: string | null) {
  if (openId.value !== id) {
    openId.value = id;
    detail.value = null;
    placementEdit.value = null;
  }
  view.value = "drafts";
  syncUrl(false);
  loadDetail().catch(report);
}

export function show(next: View) {
  if (view.value === next) return;
  view.value = next;
  syncUrl(true);
}

addEventListener("popstate", () => {
  const params = new URL(location.href).searchParams;
  view.value = params.get("view") === "einstellungen" ? "settings" : "drafts";
  if (params.get("draft")) open(params.get("draft"));
});

// ---------- Lehrplanthemen of the open draft ----------

/** Placements chosen in this tab and not yet confirmed by the server. */
const placementEdit = signal<{ draft: string; chosen: Map<string, number> } | null>(null);

/** The open draft's placements (entry → relevance 1–3), local edits first. */
export const placements = computed(() => {
  const open = detail.value;
  const edit = placementEdit.value;
  if (!open) return new Map<string, number>();
  if (edit?.draft === open.draft.id) return edit.chosen;
  const { placements, relevance } = open.curriculum;
  return new Map(placements.map(id => [id, relevance[id] ?? DEFAULT_RELEVANCE]));
});

let saving = Promise.resolve();
let unsaved = 0;
/** Saves placements in order; once all are stored the server's view takes over. */
export function savePlacements(draft: string, chosen: Map<string, number>) {
  placementEdit.value = { draft, chosen };
  const body = { placements: [...chosen].map(([entry, relevance]) => ({ entry, relevance })) };
  unsaved += 1;
  saving = saving
    .then(() => api(`/api/drafts/${draft}/placements`, "PUT", body))
    .then(() => { if (openId.value === draft) say("Lehrplanthemen gespeichert."); })
    .catch(report)
    .finally(async () => {
      unsaved -= 1;
      if (unsaved) return;
      await Promise.all([loadDetail(), loadDrafts()]).catch(report);
      if (!unsaved && placementEdit.value?.draft === draft) placementEdit.value = null;
    });
}

// ---------- Preview ----------

export type PreviewState = { marker: string; status: "loading" | "running" | "failed" | "timeout"; message?: string };
/** State of the preview frame for one draft version ("id:version"). */
export const preview = signal<PreviewState | null>(null);
export const marker = (open: DraftDetail) => open.draft.id + ":" + open.draft.version;

/** The open version ran in the preview without errors, so it may be published. */
export const previewOk = computed(() => {
  const open = detail.value;
  return !!open && !open.draft.diagnostics && preview.value?.marker === marker(open) && preview.value.status === "running";
});

// ---------- Start ----------

export async function start() {
  const [data] = await Promise.all([
    api<CurriculumData>("/api/curriculum"),
    loadProfile(),
  ]);
  curriculum.value = new Curriculum(data);
  refresh().catch(report);
  // Reload after every reconnect too: events may have been missed meanwhile.
  const changes = new EventSource("/api/events");
  changes.onopen = () => { refresh().catch(report); };
  changes.addEventListener("draft", event => {
    loadDrafts().catch(report);
    if ((event as MessageEvent).data === openId.value) loadDetail().catch(report);
  });
  changes.addEventListener("resync", () => { refresh().catch(report); });
}
