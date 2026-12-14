import type { ElementView, Json } from "../api/types";

/** An element in a line: `e12 button "Pay" id=pay`. */
export function describe(e: ElementView): string {
  const words = [e.ref, e.role];
  if (e.label) words.push(JSON.stringify(e.label));
  if (e.value) words.push(`value=${JSON.stringify(e.value)}`);
  if (e.id) words.push(`id=${e.id}`);
  if (e.t) words.push(`t=${e.t}`);
  return words.join(" ");
}

export function selectorText(s: { [key: string]: Json }): string {
  return Object.entries(s)
    .map(([k, v]) => `${k}: ${typeof v === "object" ? JSON.stringify(v) : v}`)
    .join(", ");
}
