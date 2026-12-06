import { useSignal } from "@preact/signals";
import { useRef } from "preact/hooks";
import { api } from "./api";
import type { Topic } from "./curriculum";
import { open, report, say } from "./store";

export function NewDraft({ topic }: { topic?: Topic }) {
  const details = useRef<HTMLDetailsElement>(null);
  const title = useSignal(topic && topic.label.length <= 120 ? topic.label : "");
  const busy = useSignal(false);
  const submit = async (event: Event) => {
    event.preventDefault();
    if (busy.value) return;
    busy.value = true;
    try {
      const { id } = await api<{ id: string }>("/api/drafts", "POST", { title: title.value, topic: topic?.id });

      if (details.current) details.current.open = false;
      if (!topic) title.value = "";
      open(id);
      say("Entwurf angelegt.");
    } catch (error) {
      report(error);
    } finally {
      busy.value = false;
    }
  };
  return (
    <details ref={details} class={topic ? "topic-start" : "new-draft"}>
      <summary class={topic ? undefined : "button"}>{topic?.label ?? "Neuer Entwurf"}</summary>
      <form onSubmit={submit}>
        <label>Titel <input value={title.value} onInput={e => { title.value = e.currentTarget.value; }} maxLength={120} required /></label>
        <p class="hint">Was die Übung leisten soll, beschreibst du danach deinem Web-Agenten im Chat.</p>
        <button disabled={busy.value}>Entwurf anlegen</button>
      </form>
    </details>
  );
}
