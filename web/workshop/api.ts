// Typed access to the workshop API. Errors carry the server's German message.

export type Draft = {
  id: string;
  title: string;
  brief: string;
  version: number;
  diagnostics: string | null;
};
export type DraftSummary = Draft & { placements: string[] };
export type Link = { url: string; enabled: boolean; version: number };
export type DraftCurriculum = {
  placements: string[];
  relevance: Record<string, number>;
  listing: string | null;
  source: string | null;
};
export type DraftDetail = {
  draft: Draft;
  curriculum: DraftCurriculum;
  link: Link | null;
  preview: string | null;
  validation: string | null;
};
export type Edition = {
  id: string;
  /** Subject, plus the Land when another curriculum has the same subject: "Mathematik · Niedersachsen". */
  name: string;
  subject: string;
  state: string;
  schoolType: string;
  /** What the top-level entries are: "Jahrgang", "Niveaustufe". */
  levels: string;
  label: string;
  source: string;
};
export type Entry = { id: string; edition: string; parent: string | null; position: number; label: string; short?: string };
export type CurriculumData = { curricula: Edition[]; entries: Entry[]; public: Record<string, number> };
export type Profile = { byline: string; editions: string[]; chosen: boolean };
export type Connection = { id: string; name: string };

export async function api<T = void>(path: string, method = "GET", data?: unknown, signal?: AbortSignal): Promise<T> {
  const response = await fetch(path, {
    method,
    signal,
    ...(data === undefined ? {} : { headers: { "content-type": "application/json" }, body: JSON.stringify(data) }),
  });
  if (response.status === 401) {
    location.assign("/login?next=" + encodeURIComponent(location.pathname + location.search));
    throw new Error("Bitte melde dich erneut an.");
  }
  if (!response.ok) {
    const problem = await response.json().catch(() => ({}));
    throw new Error(problem.error || `Die Anfrage ist fehlgeschlagen (${response.status}).`);
  }
  return (response.status === 204 ? undefined : await response.json()) as T;
}

/** True for a request cancelled because a newer one replaced it. */
export const aborted = (error: unknown) => error instanceof DOMException && error.name === "AbortError";
