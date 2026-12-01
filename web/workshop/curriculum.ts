// Curriculum reference data: editions (Kerncurricula, Rahmenlehrpläne) and topic trees.
import type { CurriculumData, Edition } from "./api";

export type Topic = {
  id: string;
  edition: string;
  parent: string | null;
  label: string;
  /** Short label of a top-level entry, e.g. "7/8" or "D". */
  short: string;
  /** "Physik › Doppelschuljahrgang 7/8 › …" for tooltips and search. */
  path: string;
  children: string[];
  /** Public catalog listings on this entry. */
  count: number;
};
export type EditionNode = Edition & { roots: string[]; count: number };

export const RELEVANCE: [number, string][] = [[3, "Kernthema"], [2, "Passt dazu"], [1, "Am Rande"]];
export const DEFAULT_RELEVANCE = 2;

export class Curriculum {
  editions = new Map<string, EditionNode>();
  topics = new Map<string, Topic>();
  private order = new Map<string, number>();

  constructor({ curricula, entries, public: counts }: CurriculumData) {
    for (const edition of curricula) this.editions.set(edition.id, { ...edition, roots: [], count: counts[edition.id] || 0 });
    for (const entry of entries) {
      const parent = entry.parent ? this.topics.get(entry.parent) : undefined;
      const edition = this.editions.get(entry.edition)!;
      this.topics.set(entry.id, {
        ...entry,
        short: entry.short ?? entry.label,
        path: (parent ? parent.path : edition.name) + " › " + entry.label,
        children: [],
        count: counts[entry.id] || 0,
      });
      this.order.set(entry.id, this.order.size);
      if (parent) parent.children.push(entry.id);
      else edition.roots.push(entry.id);
    }
  }

  has = (id: string) => this.topics.has(id);
  topic = (id: string) => this.topics.get(id)!;
  edition = (id: string) => this.editions.get(this.topic(id).edition)!;
  subject = (id: string) => this.edition(id).subject;
  /** The edition's display name, see Edition.name. */
  editionName = (id: string) => this.edition(id).name;

  root(id: string) {
    while (this.topic(id).parent) id = this.topic(id).parent!;
    return id;
  }

  /** The year group ("7/8") or level ("D") of an entry. */
  grade = (id: string) => this.topic(this.root(id)).short;

  /** "Physik · 7/8 · Dauermagnete": curriculum and year group give context to a label. */
  name(id: string) {
    const parts = [this.editionName(id), this.grade(id)];
    if (this.root(id) !== id) parts.push(this.topic(id).label);
    return parts.join(" · ");
  }

  /** True if an entry lies within a scope: an edition id, an entry id, or "" for everything. */
  within(entry: string, scope: string) {
    if (!scope) return true;
    for (let id: string | null = entry; id; id = this.topics.get(id)?.parent ?? null) {
      if (id === scope || this.topics.get(id)?.edition === scope) return true;
    }
    return false;
  }

  /** Known ids in curriculum order. */
  ordered(ids: Iterable<string>) {
    return [...new Set(ids)].filter(this.has).sort((a, b) => this.order.get(a)! - this.order.get(b)!);
  }
}

/** Splits a label into text and highlighted ranges for the search words. */
export function highlight(label: string, words: string[]): { text: string; mark: boolean }[] {
  const lower = label.toLocaleLowerCase("de");
  const marks: [number, number][] = [];
  for (const word of words) {
    for (let at = lower.indexOf(word); at >= 0; at = lower.indexOf(word, at + word.length)) marks.push([at, at + word.length]);
  }
  marks.sort((a, b) => a[0] - b[0]);
  const parts: { text: string; mark: boolean }[] = [];
  let done = 0;
  for (const [from, to] of marks) {
    if (to <= done) continue;
    const start = Math.max(from, done);
    if (start > done) parts.push({ text: label.slice(done, start), mark: false });
    parts.push({ text: label.slice(start, to), mark: true });
    done = to;
  }
  if (done < label.length) parts.push({ text: label.slice(done), mark: false });
  return parts;
}
