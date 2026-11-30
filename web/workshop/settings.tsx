import { useSignal } from "@preact/signals";
import { api, type Profile } from "./api";
import type { EditionNode } from "./curriculum";
import { curriculum, profile, report, say } from "./store";

export function Settings() {
  const c = curriculum.value!;
  const current = profile.value!;
  const byline = useSignal(current.byline);
  const chosen = useSignal(new Set(current.editions));
  const busy = useSignal(false);

  const save = async (event: Event, change: Partial<Pick<Profile, "byline" | "editions">>) => {
    event.preventDefault();
    busy.value = true;
    try {
      profile.value = await api<Profile>("/api/profile", "PUT", change);
      say("Einstellungen gespeichert.");
    } catch (error) {
      report(error);
    } finally {
      busy.value = false;
    }
  };
  const bySubject = new Map<string, EditionNode[]>();
  for (const edition of c.editions.values()) {
    bySubject.set(edition.subject, [...(bySubject.get(edition.subject) ?? []), edition]);
  }
  const toggle = (id: string, on: boolean) => {
    const next = new Set(chosen.value);
    if (on) next.add(id);
    else next.delete(id);
    chosen.value = next;
  };

  return (
    <div class="settings">
      <div class="draft-head"><h2>Einstellungen</h2></div>
      <section class="panel" aria-labelledby="byline-title">
        <h3 id="byline-title">Übungskatalog</h3>
        <form onSubmit={e => save(e, { byline: byline.value })}>
          <label>Öffentlicher Name
            <input value={byline.value} onInput={e => { byline.value = e.currentTarget.value; }} maxLength={100} placeholder="z. B. Frau Beispiel, Gymnasium Musterstadt" />
          </label>
          <p class="hint">Steht bei Übungen, die du im Übungskatalog veröffentlichst.</p>
          <button disabled={busy.value}>Namen speichern</button>
        </form>
      </section>
      <section class="panel" aria-labelledby="editions-title">
        <h3 id="editions-title">Meine Kerncurricula</h3>
        <p class="hint">
          Die Werkstatt bietet diese Kerncurricula zum Filtern und Zuordnen an. Andere bleiben bei den Lehrplanthemen über „Weitere …“ erreichbar.
          {!current.chosen && " Vorausgewählt sind die Kerncurricula deiner bisherigen Entwürfe."}
        </p>
        <form onSubmit={e => save(e, { editions: [...c.editions.keys()].filter(id => chosen.value.has(id)) })}>
          {[...bySubject].map(([subject, editions]) => (
            <fieldset>
              <legend>{subject}</legend>
              <div class="checklist">
                {editions.map(edition => (
                  <label class="check">
                    <input type="checkbox" checked={chosen.value.has(edition.id)} onChange={e => toggle(edition.id, e.currentTarget.checked)} />
                    <span>{edition.label} · <a href={edition.source} target="_blank" rel="noopener">Quelle</a></span>
                  </label>
                ))}
              </div>
            </fieldset>
          ))}
          <button disabled={busy.value || !chosen.value.size}>Auswahl speichern</button>
        </form>
      </section>
    </div>
  );
}
