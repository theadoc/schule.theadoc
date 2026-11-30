import { useSignal } from "@preact/signals";
import { useState } from "preact/hooks";
import type { Curriculum } from "./curriculum";
import { DEFAULT_RELEVANCE, RELEVANCE, highlight } from "./curriculum";
import { curriculum, detail, placements, profile, savePlacements, show } from "./store";

type Tree = {
  c: Curriculum;
  words: string[];
  /** Entries matching the search themselves or below. */
  shown: Set<string>;
  /** Entries with a match below them. */
  below: Set<string>;
  chosen: Map<string, number>;
  toggle: (id: string, on: boolean) => void;
};

export function Topics() {
  const c = curriculum.value!;
  const mine = profile.value!.editions.filter(id => c.editions.has(id));
  const draft = detail.value!.draft.id;
  const chosen = placements.value;
  const ids = c.ordered(chosen.keys());
  const query = useSignal("");
  const picked = useSignal<string | null>(null);
  const extra = useSignal<string[]>([]);
  const more = useSignal(false);
  // Opened for a draft without topics; afterwards the teacher decides.
  const [editorOpen] = useState(() => !ids.length);

  const save = (next: Map<string, number>) => savePlacements(draft, next);
  const toggle = (id: string, on: boolean) => {
    const next = new Map(chosen);
    if (on) next.set(id, chosen.get(id) ?? DEFAULT_RELEVANCE);
    else next.delete(id);
    save(next);
  };
  const relevance = (id: string, level: number) => save(new Map(chosen).set(id, level));

  // Tabs: Meine Kerncurricula, then others this draft uses or the teacher opened.
  const tabs = [...new Set([...mine, ...ids.map(id => c.topic(id).edition), ...extra.value])];
  const others = [...c.editions.keys()].filter(id => !tabs.includes(id));

  const words = query.value.trim().toLocaleLowerCase("de").split(/\s+/).filter(Boolean);
  const shown = new Set<string>();
  const below = new Set<string>();
  const scan = (list: string[]): boolean => {
    let any = false;
    for (const id of list) {
      const topic = c.topic(id);
      const own = words.every(word => topic.path.toLocaleLowerCase("de").includes(word));
      const sub = scan(topic.children);
      if (sub) below.add(id);
      if (own || sub) shown.add(id);
      any ||= own || sub;
    }
    return any;
  };
  const hits = new Map(tabs.map(id => [id, words.length ? scan(c.editions.get(id)!.roots) : true]));
  const placedFirst = ids.map(id => c.topic(id).edition).find(id => tabs.includes(id));
  let active = picked.value && tabs.includes(picked.value) ? picked.value : placedFirst ?? tabs[0];
  // While searching, show a curriculum that has matches.
  if (words.length && !hits.get(active)) active = tabs.find(id => hits.get(id)) ?? active;
  const edition = c.editions.get(active)!;
  const tree: Tree = { c, words, shown, below, chosen, toggle };
  const choose = (id: string) => { picked.value = id; more.value = false; };

  const keys = (event: KeyboardEvent) => {
    const step = ({ ArrowRight: 1, ArrowLeft: -1 } as Record<string, number>)[event.key];
    if (!step) return;
    const next = tabs[(tabs.indexOf(active) + step + tabs.length) % tabs.length];
    choose(next);
    (event.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-edition="${next}"]`)?.focus();
  };

  return (
    <section class="panel" aria-labelledby="topics-title">
      <h3 id="topics-title">Lehrplanthemen</h3>
      <p class="chips" aria-live="polite">
        {ids.length ? ids.map(id => {
          const name = c.name(id);
          const foreign = !mine.includes(c.topic(id).edition);
          return (
            <span class="chip" data-subject={c.subject(id)} key={id}>
              <span title={c.topic(id).path}>{name}</span>
              {foreign && <span class="foreign" title={c.edition(id).label}>anderes Kerncurriculum</span>}
              <select title="Wie genau passt die Übung zu diesem Thema?" aria-label={"Passung zu " + name}
                value={chosen.get(id)} onChange={e => relevance(id, Number(e.currentTarget.value))}>
                {RELEVANCE.map(([level, label]) => <option value={level}>{label}</option>)}
              </select>
              <button type="button" class="remove" aria-label={name + " entfernen"} onClick={() => toggle(id, false)}>×</button>
            </span>
          );
        }) : <span class="hint">Noch keine Lehrplanthemen zugeordnet.</span>}
      </p>
      <details class="topic-editor" open={editorOpen}>
        <summary>Themen zuordnen</summary>
        <div class="tabs" role="tablist" aria-label="Kerncurriculum" onKeyDown={keys}>
          {tabs.map(id => {
            const count = ids.filter(topic => c.within(topic, id)).length;
            return (
              <button type="button" role="tab" class={"tab" + (words.length && !hits.get(id) ? " muted" : "")}
                data-edition={id} aria-selected={id === active} tabIndex={id === active ? 0 : -1} onClick={() => choose(id)}>
                <span>{c.editions.get(id)!.subject}</span>
                {count > 0 && <span class="count">{count}</span>}
              </button>
            );
          })}
          {others.length > 0 && (
            <button type="button" class="tab more" aria-expanded={more.value} onClick={() => { more.value = !more.value; }}>Weitere …</button>
          )}
        </div>
        {more.value && (
          <div class="more-editions">
            <p class="hint">Weitere Kerncurricula für diesen Entwurf öffnen:</p>
            <ul>
              {others.map(id => (
                <li><button type="button" class="quiet small" onClick={() => { extra.value = [...extra.value, id]; choose(id); }}>
                  {c.editions.get(id)!.label}
                </button></li>
              ))}
            </ul>
            <p class="hint"><a href="/workshop?view=einstellungen" onClick={e => { e.preventDefault(); show("settings"); }}>Meine Kerncurricula anpassen</a></p>
          </div>
        )}
        <label class="search">Themen suchen
          <input type="search" placeholder="z. B. Brüche, Stromkreis, Optik" value={query.value}
            onInput={e => { query.value = e.currentTarget.value; }} />
        </label>
        <div class="topic-tree picker" role="tabpanel">
          <Branch ids={edition.roots} tree={tree} />
        </div>
        {words.length > 0 && !hits.get(active) && <p class="hint">Kein Thema gefunden.</p>}
        <p class="edition"><a href={edition.source} rel="noopener" target="_blank">{edition.label}</a></p>
      </details>
    </section>
  );
}

function Branch({ ids, tree }: { ids: string[]; tree: Tree }) {
  return <ul role="group">{ids.map(id => <Node key={id} id={id} tree={tree} />)}</ul>;
}

function Node({ id, tree }: { id: string; tree: Tree }) {
  const { c, words, shown, below, chosen, toggle } = tree;
  if (words.length && !shown.has(id)) return null;
  const topic = c.topic(id);
  const label = (
    <>
      <span class="label">{highlight(topic.label, words).map(part => part.mark ? <mark>{part.text}</mark> : part.text)}</span>
      {topic.count > 0 && <> <span class="count" title="Öffentliche Übungen im Katalog">{topic.count}</span></>}
    </>
  );
  // Year groups are only headings; entries below them can be chosen.
  const box = topic.parent && (
    <input type="checkbox" checked={chosen.has(id)} aria-label={topic.path} onChange={e => toggle(id, e.currentTarget.checked)} />
  );
  const empty = topic.count ? "" : "empty";
  if (!topic.children.length) return <li class={empty}><label>{box} {label}</label></li>;
  // Open branches with matches while searching, otherwise those holding chosen topics.
  const open = words.length ? below.has(id) : [...chosen.keys()].some(other => other !== id && c.within(other, id));
  return (
    <li class={empty}>
      <details open={open}>
        <summary>{box}{box && " "}{label}</summary>
        <Branch ids={topic.children} tree={tree} />
      </details>
    </li>
  );
}
