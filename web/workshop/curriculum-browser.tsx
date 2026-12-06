import { useSignal } from "@preact/signals";
import { NewDraft } from "./new-draft";
import { curriculum, profile } from "./store";

function Branch({ label, ids }: { label: string; ids: string[] }) {
  const expanded = useSignal(false);
  const c = curriculum.value!;
  return (
    <details onToggle={e => { expanded.value = e.currentTarget.open; }}>
      <summary>{label}</summary>
      {expanded.value && <ul>{ids.map(id => {
        const topic = c.topic(id);
        return <li key={id}>{topic.children.length
          ? <Branch label={topic.label} ids={topic.children} />
          : <NewDraft topic={topic} />}</li>;
      })}</ul>}
    </details>
  );
}

export function CurriculumBrowser() {
  const c = curriculum.value!;
  const editions = new Set([...profile.value!.editions, ...c.editions.keys()]);
  return (
    <section class="panel curriculum-browser" aria-labelledby="curriculum-start">
      <h2 id="curriculum-start">Entwurf aus dem Lehrplan anlegen</h2>
      <p class="hint">Öffne einen Lehrplan und wähle ein Thema für deinen Entwurf.</p>
      <div class="topic-tree"><ul>{[...editions].filter(id => c.editions.has(id)).map(id => {
        const edition = c.editions.get(id)!;
        return <li key={id}><Branch label={edition.label} ids={edition.roots} /></li>;
      })}</ul></div>
    </section>
  );
}
