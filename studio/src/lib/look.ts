/** How a guide's video looks, as its YAML says it: what Studio's Guides view shows and changes. */
import type { GuideEvent, Json, LookedStep, Says } from "../api/types";

/** Where a setting is written: in the guide's own flow, or in the workspace, for every guide. */
export type Scope = "flow" | "workspace";

/** What a flow's own `guide:` says of a setting, else the workspace's; and which of them it was. */
export function settled(name: string, own: Says, ours: Says): { value: Json | undefined; by: Scope | null } {
  if (own[name] !== undefined) return { value: own[name], by: "flow" };
  if (ours[name] !== undefined) return { value: ours[name], by: "workspace" };
  return { value: undefined, by: null };
}

export const isMap = (v: Json | undefined): v is Says => typeof v === "object" && v !== null && !Array.isArray(v);

/** `captions:`, each of whose keys the flow and the workspace may say apart; a place alone is its `at`. */
export function captionsOf(says: Says): Says {
  const c = says.captions;
  return isMap(c) ? c : typeof c === "string" ? { at: c } : {};
}

/** `captions:` with one key changed, as a person would write it: a place alone, or nothing at all. */
export function withCaption(says: Says, name: string, value: Json | undefined): Json | undefined {
  const next: Says = { ...captionsOf(says) };
  if (value === undefined) delete next[name];
  else next[name] = value;
  const keys = Object.keys(next);
  if (keys.length === 0) return undefined;
  return keys.length === 1 && keys[0] === "at" ? next.at : next;
}

/** Words for a guide's language: the same in every one, or that language's own. */
export function wordsFor(v: Json | undefined, locale: string): string {
  if (typeof v === "string") return v;
  if (!isMap(v)) return "";
  const of = v[locale] ?? v[locale.split(/[-_]/)[0]];
  return typeof of === "string" ? of : "";
}

/** Such words with that language's changed: the others' stay. */
export function withWords(v: Json | undefined, locale: string, words: string): Json | undefined {
  if (!isMap(v)) return words || undefined;
  const key = v[locale] !== undefined ? locale : locale.split(/[-_]/)[0];
  const next = { ...v };
  if (words) next[key] = words;
  else delete next[key];
  return Object.keys(next).length > 0 ? next : undefined;
}

/** Whether words can be changed here: not the app's own, nor those a run fills in. */
export function plainWords(v: Json | undefined, locale: string): boolean {
  if (isMap(v) && Object.keys(v).length === 1 && v.t !== undefined) return false;
  return !wordsFor(v, locale).includes("${");
}

/** A moment of a guide: which step's, none for the title card's, and how far from what shows that step best. */
export interface Moment {
  n: number | null;
  off: number;
}

export function momentAt(steps: LookedStep[], at: number): Moment {
  const step = steps.filter((s) => s.start <= at + 0.001).at(-1);
  return { n: step?.n ?? null, off: at - (step?.at ?? 0) };
}

/** Where the same moment is once another look has made the steps longer or shorter; at first, the first step's best. */
export function goingOn(steps: LookedStep[], seconds: number, was: Moment | null): number {
  if (!was) return steps[0]?.at ?? 0;
  const i = steps.findIndex((s) => s.n === was.n);
  const { start, at } = steps[i] ?? { start: 0, at: 0 };
  const end = steps[i + 1]?.start ?? seconds;
  return Math.max(start, Math.min(at + was.off, end - 0.05));
}

/** A guide's video being drawn, or how that ended. */
export interface Drawing {
  guide: string;
  running: boolean;
  lines: Array<{ text: string; wrong: boolean }>;
  end?: "done" | "stopped" | "failed";
}

export function drawn(was: Drawing | null, e: GuideEvent): Drawing {
  const now = was?.guide === e.guide ? was : { guide: e.guide, running: true, lines: [] };
  switch (e.state) {
    case "started":
      return { guide: e.guide, running: true, lines: [] };
    case "said":
      return { ...now, lines: [...now.lines, { text: e.line, wrong: e.wrong }] };
    case "failed": {
      // Said already, most often, as the line that went wrong.
      const told = now.lines.some((l) => l.text === e.message);
      return { ...now, running: false, end: "failed", lines: told ? now.lines : [...now.lines, { text: e.message, wrong: true }] };
    }
    default:
      return { ...now, running: false, end: e.state };
  }
}
