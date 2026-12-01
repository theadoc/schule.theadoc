import { signal, useSignal } from "@preact/signals";
import { useEffect, useRef } from "preact/hooks";
import { api, type Connection } from "./api";
import { copy } from "./copy";
import { curriculum, drafts, open, openId, profile, report, say } from "./store";

// Sidebar filter: Kerncurriculum → Doppeljahrgang → Themenbereich, each step optional.
const filter = signal({ edition: "", grade: "", topic: "" });

export function Sidebar() {
  return (
    <aside class="sidebar">
      <div class="sidebar-head"><h1>Werkstatt</h1></div>
      <NewDraft />
      <Drafts />
      <Connect />
    </aside>
  );
}

function NewDraft() {
  const details = useRef<HTMLDetailsElement>(null);
  const title = useSignal("");
  const busy = useSignal(false);
  const submit = async (event: Event) => {
    event.preventDefault();
    busy.value = true;
    try {
      const { id } = await api<{ id: string }>("/api/drafts", "POST", { title: title.value });
      title.value = "";
      details.current!.open = false;
      open(id);
      say("Entwurf angelegt.");
    } catch (error) {
      report(error);
    } finally {
      busy.value = false;
    }
  };
  return (
    <details ref={details} class="new-draft">
      <summary class="button">Neuer Entwurf</summary>
      <form onSubmit={submit}>
        <label>Titel <input value={title.value} onInput={e => { title.value = e.currentTarget.value; }} maxLength={120} required /></label>
        <p class="hint">Was die Übung leisten soll, beschreibst du danach deinem Web-Agenten im Chat.</p>
        <button disabled={busy.value}>Entwurf anlegen</button>
      </form>
    </details>
  );
}

/** One choice among a few short options, or a dropdown when they are many or long. */
function Segments({ label, all, options, value, pick }: {
  label: string;
  /** The dropdown's text for "" (no restriction). */
  all: string;
  /** [id, short text, full text for the dropdown] */
  options: [string, string, string][];
  value: string;
  pick: (id: string) => void;
}) {
  if (options.length > 4 || options.some(([, text]) => text.length > 12)) {
    return (
      <select class="filter-select" aria-label={label} value={value} onChange={e => pick(e.currentTarget.value)}>
        <option value="">{all}</option>
        {options.map(([id, , full]) => <option value={id}>{full}</option>)}
      </select>
    );
  }
  return (
    <div class="segments" role="group" aria-label={label}>
      {[["", "Alle"], ...options].map(([id, text]) => (
        <button type="button" class="segment" aria-pressed={id === value} onClick={() => pick(id)}>{text}</button>
      ))}
    </div>
  );
}

function Drafts() {
  const c = curriculum.value!;
  const mine = profile.value!.editions.filter(id => c.editions.has(id));
  let { edition, grade, topic } = filter.value;
  // A Kerncurriculum removed in the settings drops out of the filter.
  if (edition && !mine.includes(edition)) edition = grade = topic = "";
  const scope = topic || grade || edition;
  const list = drafts.value;
  const visible = list && (scope ? list.filter(draft => draft.placements.some(id => c.has(id) && c.within(id, scope))) : list);
  return (
    <>
      <fieldset class="filter">
        <legend>Entwürfe filtern</legend>
        {mine.length > 1 && (
          <Segments label="Kerncurriculum" all="Alle Kerncurricula" value={edition}
            options={mine.map(id => { const { name } = c.editions.get(id)!; return [id, name, name]; })}
            pick={id => { filter.value = { edition: id, grade: "", topic: "" }; }} />
        )}
        {(edition || mine.length === 1) && (() => {
          const current = edition || mine[0];
          const { levels, roots } = c.editions.get(current)!;
          return (
            <Segments label={levels} all="Alle Stufen" value={grade}
              options={roots.map(id => [id, c.topic(id).short, c.topic(id).label])}
              pick={id => { filter.value = { edition: current, grade: id, topic: "" }; }} />
          );
        })()}
        {grade && (
          <select id="topic-filter" aria-label="Themenbereich" value={topic}
            onChange={e => { filter.value = { edition, grade, topic: e.currentTarget.value }; }}>
            <option value="">Alle Themenbereiche</option>
            {c.topic(grade).children.map(id => <option value={id}>{c.topic(id).label}</option>)}
          </select>
        )}
      </fieldset>
      <nav class="drafts" aria-label="Entwürfe">
        {visible?.map(draft => {
          const known = c.ordered(draft.placements);
          const subjects = [...new Set(known.map(c.subject))];
          const names = [...new Set(known.map(c.editionName))];
          const grades = [...new Set(known.map(c.grade))];
          return (
            <button type="button" class="draft" key={draft.id}
              data-subject={subjects.length === 1 ? subjects[0] : undefined}
              aria-current={draft.id === openId.value ? "true" : undefined}
              onClick={() => open(draft.id)}>
              <span class="draft-title">{draft.title}</span>
              <span class="draft-meta">{names.length ? names.join(", ") + " · " + grades.join(", ") : "Ohne Lehrplanthema"}</span>
            </button>
          );
        })}
      </nav>
      {visible && !visible.length && (
        <p class="hint">{list!.length ? "Keine Entwürfe zu diesem Filter." : "Noch keine Entwürfe."}</p>
      )}
    </>
  );
}

function Connect() {
  const endpoint = useSignal("");
  const connections = useSignal<Connection[]>([]);
  const load = () => api<Connection[]>("/api/oauth/connections").then(list => { connections.value = list; });
  useEffect(() => {
    api<{ url: string }>("/api/connector").then(({ url }) => { endpoint.value = url; }).catch(report);
    load().catch(report);
  }, []);
  const disconnect = async (id: string) => {
    try {
      await api("/api/oauth/connections/" + id, "DELETE");
      await load();
      say("Verbindung getrennt.");
    } catch (error) {
      report(error);
    }
  };
  return (
    <details class="connect" onToggle={e => { if (e.currentTarget.open) load().catch(report); }}>
      <summary>Web-Agent verbinden</summary>
      <p>Füge die MCP-Adresse als benutzerdefinierten Connector hinzu und erlaube dem Agenten Zugriff auf deine Entwürfe.</p>
      <label>MCP-Adresse <input value={endpoint.value} readOnly /></label>
      <button type="button" class="quiet small" onClick={() => copy(endpoint.value, "Adresse kopiert.")}>Adresse kopieren</button>
      {connections.value.map(({ id, name }) => (
        <p key={id}>{name} <button type="button" class="quiet" onClick={() => disconnect(id)}>Trennen</button></p>
      ))}
    </details>
  );
}
