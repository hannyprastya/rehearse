/** Which element on the screen a flow's step is for, to show the step there as it runs. */
import { yamlLanguage } from "@codemirror/lang-yaml";
import type { SyntaxNode } from "@lezer/common";
import type { ElementView, ScreenView } from "../api/types";
import { BESIDE } from "../flow/yaml";

/** The parts of a selector the page can match by itself; a step with any other is shown on no element. */
const KNOWN = ["id", "t", "text", "role", "value"];
/** Verbs whose words alone say which element. */
const BY_WORDS = ["tap", "doubleTap", "longPress", "see"];
/** Verbs that touch what they are for, so a ripple is shown there. */
const TOUCHES = ["tap", "doubleTap", "longPress", "setText", "chooseFile"];

type Pairs = Map<string, string | Pairs | null>;

function read(text: string, node: SyntaxNode): string | Pairs | null {
  if (node.name === "Literal") return text.slice(node.from, node.to);
  if (node.name === "QuotedLiteral") {
    const raw = text.slice(node.from, node.to);
    if (raw.startsWith("'")) return raw.slice(1, -1).replaceAll("''", "'");
    try {
      return JSON.parse(raw) as string;
    } catch {
      return null;
    }
  }
  return node.name === "FlowMapping" || node.name === "BlockMapping" ? pairs(text, node) : null;
}

function pairs(text: string, map: SyntaxNode): Pairs {
  const out: Pairs = new Map();
  for (const pair of map.getChildren("Pair")) {
    const key = pair.getChild("Key");
    if (!key) continue;
    let value: string | Pairs | null = null;
    for (let c = key.nextSibling; c; c = c.nextSibling) if (c.name !== ":" && c.name !== "Comment") value = read(text, c);
    out.set(text.slice(key.from, key.to).replace(/^["']|["']$/g, ""), value);
  }
  return out;
}

export interface Aim {
  element: ElementView;
  /** Whether the step touches it, not only looks. */
  touches: boolean;
}

/**
 * The element a step is for, among those on the screen now. Nothing when that is not plain: no
 * element matches or several do, it is another app's step, or its selector says more than the
 * page can tell, such as a pattern, a variable or a place beside another element.
 */
export function aimOf(step: string, screen: ScreenView | null, selectorKeys: string[]): Aim | null {
  if (!screen) return null;
  const map = yamlLanguage.parser.parse(step).topNode.getChild("Document")?.getChild("BlockMapping");
  if (!map) return null;
  const all = pairs(step, map);
  if ((all.get("on") ?? screen.app) !== screen.app) return null;
  const verb = [...all.keys()].find((k) => !BESIDE.includes(k));
  if (!verb) return null;
  const value = all.get(verb) ?? null;
  const args: Pairs | null = typeof value === "string" && BY_WORDS.includes(verb) ? new Map([["text", value]]) : value instanceof Map ? value : null;
  if (!args) return null;

  const asked = [...args].filter(([k]) => KNOWN.includes(k) || selectorKeys.includes(k));
  if (asked.length === 0) return null;
  for (const [k, v] of asked) {
    if (!KNOWN.includes(k) || typeof v !== "string" || v.includes("${") || (v.length > 1 && v.startsWith("/") && v.endsWith("/"))) return null;
  }
  const is = (e: ElementView, k: string, v: string) =>
    k === "text" ? e.label === v || (e.label ?? "").split("\n").some((l) => l.trim() === v) : e[k as "id" | "t" | "role" | "value"] === v;
  const found = screen.elements.filter((e) => asked.every(([k, v]) => is(e, k, v as string)));
  return found.length === 1 ? { element: found[0], touches: TOUCHES.includes(verb) } : null;
}
