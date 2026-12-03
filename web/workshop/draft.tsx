import { signal, useSignal } from "@preact/signals";
import { useCallback, useMemo } from "preact/hooks";
import { api } from "./api";
import { copy } from "./copy";
import { Topics } from "./topics";
import {
  curriculum, detail, loadDetail, loadProfile, marker, placements, preview, previewOk, profile, report, say, show,
} from "./store";

export function DraftView() {
  const open = detail.value;
  if (!open) return <p class="hint" role="status">Entwurf wird geladen …</p>;
  // Keyed by draft, so per-draft UI state (search, open editor) starts fresh.
  return (
    <div id="selected" key={open.draft.id}>
      <DraftHead />
      <Preview />
      <Topics />
      <Sharing />
    </div>
  );
}

function DraftHead() {
  const c = curriculum.value!;
  const { draft, curriculum: meta } = detail.value!;
  // The same names as the chips under Lehrplanthemen.
  const ids = c.ordered(placements.value.keys());
  return (
    <div class="draft-head">
      <h2>{draft.title}</h2>
      {ids.length > 0 && (
        <p class="tags">
          {ids.map(id => <span class="tag subject" data-subject={c.subject(id)} title={c.topic(id).path}>{c.name(id)}</span>)}
        </p>
      )}
      {meta.source && <p class="hint">Übernommen von {meta.source}</p>}
    </div>
  );
}

const PREVIEW_TIMEOUT = 10000;
const previewHeight = signal(320);

/** The frame showing the open draft. Attached at commit, before it can load. */
let running: { frame: HTMLIFrameElement; marker: string; draft: string; version: number; timeout: number } | null = null;

function attach(frame: HTMLIFrameElement | null, current: string, draft: string, version: number) {
  if (running) clearTimeout(running.timeout);
  running = null;
  if (!frame) return;
  preview.value = { marker: current, status: "loading" };
  const timeout = setTimeout(() => {
    if (preview.value?.marker === current && preview.value.status === "loading") {
      preview.value = { marker: current, status: "timeout" };
    }
  }, PREVIEW_TIMEOUT);
  running = { frame, marker: current, draft, version, timeout };
  // Only the exercise's own document loads once; a second load means it navigated away.
  let loads = 0;
  frame.addEventListener("load", () => {
    if (++loads < 2 || running?.frame !== frame) return;
    frame.removeAttribute("src");
    fail(current, draft, version, timeout, "Die Übung hat versucht, ihre Seite zu verlassen, und wurde beendet.");
  });
}

function fail(current: string, draft: string, version: number, timeout: number, message: string) {
  clearTimeout(timeout);
  preview.value = { marker: current, status: "failed", message };
  // Stored with the draft, so the web agent learns about it too.
  api(`/api/drafts/${draft}/diagnostics`, "POST", { version, message }).catch(report);
}

addEventListener("message", ({ source, origin, data }: MessageEvent) => {
  if (!running || source !== running.frame.contentWindow || origin !== "null" || !data) return;
  const { marker: current, draft, version, timeout } = running;
  if (data.type === "thia:ready") {
    (source as Window).postMessage({ type: "thia:init", progress: null }, "*");
  } else if (data.type === "thia:height" && Number.isFinite(data.height)) {
    previewHeight.value = Math.max(320, Math.min(4000, data.height + 2));
  } else if (data.type === "thia:running") {
    clearTimeout(timeout);
    preview.value = { marker: current, status: "running" };
  } else if (data.type === "thia:failed") {
    const message = typeof data.message === "string" && data.message.trim()
      ? data.message.slice(0, 500) : "JavaScript-Fehler in der Vorschau.";
    fail(current, draft, version, timeout, message);
  }
});

function Preview() {
  const open = detail.value!;
  const { draft, validation } = open;
  const current = marker(open);
  const restarts = useSignal(0);
  // The signed URL changes with every reload of the draft; the frame only
  // restarts for a new version or on request.
  const src = useMemo(() => open.preview, [current, restarts.value]);
  const ref = useCallback((frame: HTMLIFrameElement | null) => attach(frame, current, draft.id, draft.version), [src]);

  const restart = async () => {
    try {
      await loadDetail(); // a fresh signed URL
      restarts.value += 1;
    } catch (error) {
      report(error);
    }
  };

  const state = preview.value?.marker === current ? preview.value : null;
  const status = !src ? validation
    : draft.diagnostics ?? (state?.status === "failed" ? state.message
      : state?.status === "timeout" ? "Vorschau konnte nicht geladen werden."
      : state?.status === "running" ? "" : "Vorschau wird geladen …");
  return (
    <section class="panel preview" aria-labelledby="preview-title">
      <h3 id="preview-title">Vorschau</h3>
      <p id="preview-status" role="status">{status}</p>
      {src && (
        <iframe key={src} ref={ref} src={src} title={"Vorschau: " + draft.title}
          sandbox="allow-scripts allow-forms" height={previewHeight.value} hidden={state?.status !== "running"} />
      )}
      {src && <button id="preview-again" type="button" class="quiet small" onClick={restart}>Vorschau neu starten</button>}
      <p class="hint">Beschreibe deinem verbundenen Web-Agenten im Chat, was die Übung leisten soll, und nenne den Titel des Entwurfs. Seine Änderungen erscheinen hier sofort.</p>
    </section>
  );
}

function Sharing() {
  const { draft, link, curriculum: meta } = detail.value!;
  const byline = profile.value!.byline;
  const busy = useSignal(false);
  const name = useSignal("");
  const consent = useSignal(false);
  const ready = previewOk.value;
  const placed = placements.value.size > 0;

  const act = async (work: () => Promise<unknown>, message: string) => {
    if (busy.value) return;
    busy.value = true;
    try {
      await work();
      await loadDetail();
      say(message);
    } catch (error) {
      report(error);
    } finally {
      busy.value = false;
    }
  };
  const base = `/api/drafts/${draft.id}`;
  const publishLink = () => act(() => api(base + "/publish", "POST", { version: draft.version }), "Übung veröffentlicht.");
  const disable = () => act(() => api(base + "/disable", "POST"), "Link deaktiviert.");
  const list = (event: Event) => {
    event.preventDefault();
    act(async () => {
      await api(base + "/catalog", "POST", { version: draft.version, consent: consent.value, ...(byline ? {} : { byline: name.value }) });
      consent.value = false;
      if (!byline) await loadProfile();
    }, "Im Katalog veröffentlicht.");
  };
  const withdraw = () => act(() => api(base + "/catalog", "DELETE"), "Eintrag zurückgezogen.");

  const linkStatus = !link ? "Diese Übung ist noch nicht veröffentlicht."
    : !link.enabled ? "Der Link ist deaktiviert."
    : link.version !== draft.version ? "Der Link zeigt die bisherige Veröffentlichung."
    : "Der Link zeigt die aktuelle Veröffentlichung.";
  return (
    <section class="panel sharing" aria-labelledby="sharing-title">
      <h3 id="sharing-title">Freigabe</h3>
      <h4>Link für Lernende</h4>
      <p role="status">{linkStatus}</p>
      {link?.enabled && (
        <p class="link-row">
          <a href={link.url} target="_blank" rel="noopener noreferrer">Übung öffnen</a>
          <button type="button" class="quiet small" onClick={() => copy(link.url, "Link kopiert.")}>Link kopieren</button>
        </p>
      )}
      <div class="actions">
        <button type="button" onClick={publishLink}
          disabled={busy.value || !ready || (link?.enabled && link.version === draft.version)}>
          {link ? "Erneut veröffentlichen" : "Veröffentlichen"}
        </button>
        {link?.enabled && <button type="button" class="quiet" onClick={disable} disabled={busy.value}>Link deaktivieren</button>}
      </div>

      <h4>Übungskatalog</h4>
      {meta.listing && (
        <p class="link-row">
          <a href={"/catalog/" + meta.listing}>Eintrag ansehen</a>
          <button type="button" class="quiet small" onClick={withdraw} disabled={busy.value}>Eintrag zurückziehen</button>
        </p>
      )}
      {!placed ? (
        <p class="hint">Ordne zuerst Lehrplanthemen zu, um die Übung im Katalog zu veröffentlichen.</p>
      ) : (
        <form onSubmit={list}>
          {byline ? (
            <p class="hint">Erscheint unter deinem Namen „{byline}“ und den Lehrplanthemen oben.{" "}
              <a href="/workshop?view=einstellungen" onClick={e => { e.preventDefault(); show("settings"); }}>Namen ändern</a></p>
          ) : (
            <label>Öffentlicher Name <input value={name.value} onInput={e => { name.value = e.currentTarget.value; }} maxLength={100} required /></label>
          )}
          <label class="check">
            <input type="checkbox" checked={consent.value} onChange={e => { consent.value = e.currentTarget.checked; }} required />
            {" "}Andere Lehrkräfte dürfen diese Übung samt bearbeitbaren Dateien übernehmen, anpassen und mit Lernenden teilen.
          </label>
          <button disabled={busy.value || !ready}>{meta.listing ? "Katalogeintrag aktualisieren" : "Im Katalog veröffentlichen"}</button>
        </form>
      )}
    </section>
  );
}
