/**
 * A flow's text: where its steps are, a step put in or written, a new flow
 * made from another. The text is the person's: whatever is not touched stays
 * as it is, its comments and spacing too.
 */
import { yamlLanguage } from "@codemirror/lang-yaml";
import type { SyntaxNode } from "@lezer/common";
import type { Json, Step } from "../api/types";

export interface StepAt {
  index: number;
  /** The line its dash is on, from 1. */
  line: number;
  /** Where its dash is, and where its text ends. */
  from: number;
  to: number;
  /** The step by itself, with no dash and no indent: what the session takes. */
  text: string;
}

interface Section {
  /** The pair's own place, and its value's, if it has one. */
  from: number;
  to: number;
  value: SyntaxNode | null;
}

function childrenOf(node: SyntaxNode, name: string): SyntaxNode[] {
  const out: SyntaxNode[] = [];
  for (let c = node.firstChild; c; c = c.nextSibling) if (c.name === name) out.push(c);
  return out;
}

/** A key of the flow itself (`steps`, `teardown`), not one further in. */
function section(text: string, key: string): Section | null {
  const doc = yamlLanguage.parser.parse(text).topNode.getChild("Document");
  const map = doc?.getChild("BlockMapping");
  if (!map) return null;
  for (const pair of childrenOf(map, "Pair")) {
    const k = pair.getChild("Key");
    if (!k || text.slice(k.from, k.to).replace(/^["']|["']$/g, "") !== key) continue;
    let value: SyntaxNode | null = null;
    for (let c = k.nextSibling; c; c = c.nextSibling) {
      if (c.name !== ":" && c.name !== "Comment") value = c;
    }
    return { from: pair.from, to: pair.to, value };
  }
  return null;
}

function lineAt(text: string, pos: number): number {
  let n = 1;
  for (let i = text.indexOf("\n"); i !== -1 && i < pos; i = text.indexOf("\n", i + 1)) n++;
  return n;
}

/** How far a place is from the start of its line. */
function column(text: string, pos: number): number {
  return pos - (text.lastIndexOf("\n", pos - 1) + 1);
}

/** The flow's own steps, not those a `repeat` or the teardown holds. */
export function stepsOf(text: string): StepAt[] {
  const value = section(text, "steps")?.value;
  if (value?.name !== "BlockSequence") return [];
  return childrenOf(value, "Item").map((item, index) => {
    // The dash is a node of its own, just before what it holds.
    const dash = item.prevSibling?.from ?? item.from;
    let start = item.from;
    while (text[start] === " ") start++;
    const body = text.slice(start, item.to).trimEnd();
    const indent = column(text, start);
    const lines = body.split("\n");
    const own = lines.map((l, i) => (i === 0 ? l : l.slice(Math.min(indent, l.length - l.trimStart().length))));
    return { index, line: lineAt(text, dash), from: dash, to: start + body.length, text: own.join("\n") };
  });
}

/** The text with a step added after the last one, and where that is. */
export function addStep(text: string, step: string): { text: string; index: number } {
  const put = (indent: string) => `${indent}- ${step.split("\n").join(`\n${indent}  `)}`;
  const steps = stepsOf(text);
  const last = steps.at(-1);
  if (last) {
    const indent = " ".repeat(column(text, last.from));
    // After the line it ends on, so a comment beside it stays with it.
    const end = text.indexOf("\n", last.to);
    const at = end === -1 ? text.length : end;
    return { text: `${text.slice(0, at)}\n${put(indent)}${text.slice(at)}`, index: steps.length };
  }
  const at = section(text, "steps");
  if (!at) {
    const before = text.trimEnd();
    return { text: `${before}${before ? "\n" : ""}steps:\n${put("  ")}\n`, index: 0 };
  }
  if (at.value?.name === "FlowSequence" && text.slice(at.value.from + 1, at.value.to - 1).trim()) {
    throw new Error("The steps are written on one line, in [ ]. Put each on a line of its own to add to them.");
  }
  // `steps:` with nothing in it, or `steps: []`.
  const colon = text.indexOf(":", at.from) + 1;
  const end = at.value ? at.value.to : colon;
  return { text: `${text.slice(0, colon)}\n${put("  ")}${text.slice(end)}`, index: 0 };
}

/** A step as an item of a list this far in. */
function item(step: string, pad: string): string {
  return `${pad}- ${step.split("\n").join(`\n${pad}  `)}`;
}

/**
 * The text in three: before the steps, each step's own lines, and after them. A step's lines
 * begin with the comments over it, so they go where it goes.
 */
function parts(text: string): { before: string; steps: string[]; after: string; pad: string } {
  const steps = stepsOf(text);
  const first = steps[0];
  if (!first) throw new Error("There are no steps.");
  const whole = text.endsWith("\n") ? text : `${text}\n`;
  const begin = whole.indexOf("\n", section(whole, "steps")?.from ?? 0) + 1;
  let at = begin;
  const own = steps.map((s) => {
    const end = whole.indexOf("\n", s.to) + 1;
    const lines = whole.slice(at, end);
    at = end;
    return lines;
  });
  return { before: whole.slice(0, begin), steps: own, after: whole.slice(at), pad: " ".repeat(column(text, first.from)) };
}

/** The text with its steps' lines as `change` leaves them. */
function rearranged(text: string, change: (steps: string[], pad: string) => string[]): string {
  const p = parts(text);
  return p.before + change(p.steps, p.pad).join("") + p.after;
}

/** The text with a step put before the one at `index`, or after the last. */
export function insertStep(text: string, index: number, step: string): string {
  if (index >= stepsOf(text).length) return addStep(text, step).text;
  return rearranged(text, (all, pad) => [...all.slice(0, index), `${item(step, pad)}\n`, ...all.slice(index)]);
}

export function removeSteps(text: string, from: number, to: number): string {
  return rearranged(text, (all) => all.filter((_, i) => i < from || i > to));
}

/** The text with a step moved to be the `to`th. */
export function moveStep(text: string, from: number, to: number): string {
  return rearranged(text, (all) => {
    const rest = all.filter((_, i) => i !== from);
    return [...rest.slice(0, to), all[from], ...rest.slice(to)];
  });
}

/** The text with a step written anew, its comments kept. */
export function replaceStep(text: string, index: number, step: string): string {
  const s = stepsOf(text)[index];
  if (!s) throw new Error("That step is gone.");
  const pad = " ".repeat(column(text, s.from));
  return text.slice(0, s.from) + item(step, pad).slice(pad.length) + text.slice(s.to);
}

/** A steps file holding these. */
export function stepsFile(name: string, steps: string[]): string {
  return `name: ${scalar(name)}\nsteps:\n${steps.map((s) => item(s, "  ")).join("\n")}\n`;
}

/** A word, a path, or a length of time (`2s`): text in YAML with no quotes. */
const PLAIN = /^([A-Za-z_][A-Za-z0-9_.\-/]*|\d+(\.\d+)?(ms|s|m|h))$/;
const FIRST = ["id", "t", "text", "role", "file", "width"];
/** Words YAML reads as something other than text, in one version of it or another. */
const NOT_TEXT = /^(true|false|yes|no|on|off|y|n|null|nan|inf)$/i;

/** Text as YAML reads it back: plain where it can be, else quoted. */
export function scalar(v: string): string {
  return PLAIN.test(v) && !NOT_TEXT.test(v) ? v : JSON.stringify(v);
}

function value(v: Json, top: boolean): string {
  if (typeof v === "string") return scalar(v);
  if (v === null) return top ? "" : "null";
  if (typeof v !== "object") return String(v);
  if (Array.isArray(v)) return `[${v.map((x) => value(x, false)).join(", ")}]`;
  // The server gives keys by the alphabet; a person says which element first, and the width before the height.
  const rank = (k: string) => (FIRST.includes(k) ? FIRST.indexOf(k) : FIRST.length);
  const parts = Object.entries(v).sort(([a], [b]) => rank(a) - rank(b)).map(([k, x]) => `${scalar(k)}: ${value(x as Json, false)}`);
  return parts.length ? `{ ${parts.join(", ")} }` : "{}";
}

/** The keys that may sit beside a step's verb. */
export const BESIDE = ["on", "timeout", "settle", "when", "label", "optional", "say", "show"];

/** A step as a person would write it: `tap: { id: pay }`, with what is beside its verb on lines of its own. */
export function writeStep(step: Step): string {
  const keys = Object.keys(step);
  const order = [...keys.filter((k) => k === "on"), ...keys.filter((k) => !BESIDE.includes(k))];
  for (const k of keys) if (!order.includes(k)) order.push(k);
  return order.map((k) => `${k === "on" ? "on" : scalar(k)}: ${value(step[k] as Json, true)}`.trimEnd()).join("\n");
}

/** A step's verb. */
export function verbOf(step: Step): string {
  return Object.keys(step).find((k) => !BESIDE.includes(k)) ?? "";
}

/** The verb's arguments: for a `system:` step, those of the step it holds. */
function argsOf(step: Step): { [k: string]: Json } | null {
  const a = step[verbOf(step)];
  if (a === null || typeof a !== "object" || Array.isArray(a)) return null;
  return verbOf(step) === "system" ? argsOf(a as Step) : (a as { [k: string]: Json });
}

/** A step with the one argument it lacked. */
export function withArgument(step: Step, name: string, given: string): Step {
  const copy = structuredClone(step);
  const args = argsOf(copy);
  if (args) args[name] = given;
  return copy;
}

/** The verb's arguments with these in place of those that say which element: `keys` are a selector's. */
export function withSelector(step: Step, selector: { [k: string]: Json }, keys: string[]): Step {
  const copy = structuredClone(step);
  const args = argsOf(copy);
  if (!args) return copy;
  const own = Object.entries(args).filter(([k]) => !keys.includes(k));
  for (const k of Object.keys(args)) delete args[k];
  Object.assign(args, structuredClone(selector), Object.fromEntries(own));
  return copy;
}

/** Whether a step says which element by a selector of its own. */
export function hasSelector(step: Step, keys: string[]): boolean {
  return Object.keys(argsOf(step) ?? {}).some((k) => keys.includes(k));
}

/** A new flow on another's apps, devices, setup and variables: its name, and no steps yet. */
export function newFlow(from: string, name: string): string {
  const keep = ["app", "apps", "devices", "setup", "vars", "accounts", "reverse"];
  const doc = yamlLanguage.parser.parse(from).topNode.getChild("Document");
  const map = doc?.getChild("BlockMapping");
  const parts = [`name: ${scalar(name)}`];
  for (const pair of map ? childrenOf(map, "Pair") : []) {
    const k = pair.getChild("Key");
    if (k && keep.includes(from.slice(k.from, k.to))) parts.push(from.slice(pair.from, pair.to).trimEnd());
  }
  return `${parts.join("\n")}\nsteps:\n`;
}

/** The workspace's text with a setting added at its end, and the line it is on; one that is there already is only found. */
export function addSetting(text: string, name: string, written: string): { text: string; line: number } {
  const there = section(text, name);
  if (there) return { text, line: lineAt(text, there.from) };
  const before = text.trimEnd();
  const all = `${before}${before ? "\n" : ""}${written}\n`;
  return { text: all, line: lineAt(all, before ? before.length + 1 : 0) };
}

/** Where the line a place is on ends. */
function lineEnd(text: string, pos: number): number {
  const at = text.indexOf("\n", pos);
  return at === -1 ? text.length : at;
}

/** Where a node's text ends: a block's node goes on to the next one. */
function endOf(text: string, node: { from: number; to: number }): number {
  return node.from + text.slice(node.from, node.to).trimEnd().length;
}

/** The text with the lines from one place to another taken out. */
function withoutLines(text: string, from: number, to: number): string {
  const start = from - column(text, from);
  const end = lineEnd(text, to);
  // Its last lines go with the line break before them.
  if (end === text.length) return text.slice(0, Math.max(0, start - 1));
  return text.slice(0, start) + text.slice(end + 1);
}

/**
 * The text with `name` set in the map that `key` holds (`guide: { theme: dark }`), or taken out of it
 * when there is no value; a map left with nothing goes too. Nothing else moves. Where the key is not there
 * yet, a flow gets it before its steps, any other text at its end: in lines of its own, or in `one`.
 */
export function setUnder(text: string, key: string, name: string, v: Json | undefined, one = false): string {
  const at = section(text, key);
  const written = v === undefined ? null : `${scalar(name)}: ${value(v, false)}`;
  if (!at) {
    if (written === null) return text;
    const fresh = one ? `${key}: { ${written} }` : `${key}:\n  ${written}`;
    const steps = section(text, "steps");
    if (!steps) return addSetting(text, key, fresh).text.replace(/\n$/, text.endsWith("\n") || !text ? "\n" : "");
    // After what is before the steps, so that a comment over them stays theirs.
    const before = text.slice(0, steps.from).split("\n");
    while (before.length > 0 && /^(#|\s*$)/.test(before[before.length - 1])) before.pop();
    const lines = before.join("\n");
    return `${lines}${lines ? "\n" : ""}${fresh}\n${text.slice(lines ? lines.length + 1 : 0)}`;
  }
  const map = at.value;
  if (map?.name !== "BlockMapping" && map?.name !== "FlowMapping") {
    if (map && text.slice(map.from, map.to).trim() !== "null" && text.slice(map.from, map.to).trim() !== "~") {
      throw new Error(`\`${key}\` is written in a way that can't be changed here: change it in the YAML.`);
    }
    if (written === null) return text;
    const colon = text.indexOf(":", at.from) + 1;
    return `${text.slice(0, colon)} { ${written} }${text.slice(map ? map.to : colon)}`;
  }
  const pairs = childrenOf(map, "Pair");
  const nameOf = (p: SyntaxNode) => {
    const k = p.getChild("Key");
    return k ? text.slice(k.from, k.to).trim().replace(/^["']|["']$/g, "") : "";
  };
  const index = pairs.findIndex((p) => nameOf(p) === name);
  const own = pairs[index];
  const flow = map.name === "FlowMapping";
  if (own) {
    if (written === null) {
      if (pairs.length === 1) return withoutLines(text, at.from, endOf(text, at));
      if (!flow) return withoutLines(text, own.from, endOf(text, own));
      const [from, to] = index > 0 ? [endOf(text, pairs[index - 1]), endOf(text, own)] : [own.from, pairs[1].from];
      return text.slice(0, from) + text.slice(to);
    }
    const colon = text.indexOf(":", own.getChild("Key")?.to ?? own.from) + 1;
    return `${text.slice(0, colon)} ${value(v as Json, false)}${text.slice(Math.max(colon, endOf(text, own)))}`;
  }
  if (written === null) return text;
  const last = pairs.at(-1);
  if (!last) return `${text.slice(0, map.from)}{ ${written} }${text.slice(map.to)}`;
  if (flow) return `${text.slice(0, endOf(text, last))}, ${written}${text.slice(endOf(text, last))}`;
  const end = lineEnd(text, endOf(text, last));
  return `${text.slice(0, end)}\n${" ".repeat(column(text, last.from))}${written}${text.slice(end)}`;
}

/** Whether the text has this key at its top. */
export function hasKey(text: string, name: string): boolean {
  return section(text, name) !== null;
}

/**
 * The workspace's text with another environment under `environments:`, after those there: a copy
 * of the first (`dev`, most often), for the person to change, so that no variable is forgotten.
 */
export function addEnvironment(text: string, name: string): string {
  const fresh = (pad: string) => `${pad}${name}:\n${pad}  vars:\n${pad}    site: https://example.com`;
  const at = section(text, "environments");
  if (!at) {
    const before = text.trimEnd();
    return `${before}${before ? "\n" : ""}environments:\n${fresh("  ")}\n`;
  }
  if (at.value?.name === "BlockMapping") {
    const pairs = childrenOf(at.value, "Pair");
    const [first, last] = [pairs.at(0), pairs.at(-1)];
    const key = first?.getChild("Key");
    if (first && last && key) {
      const pad = " ".repeat(column(text, last.from));
      const copy = `${pad}${name}${text.slice(key.to, first.to).trimEnd()}`;
      const end = last.from + text.slice(last.from, last.to).trimEnd().length;
      const line = text.indexOf("\n", end);
      const put = line === -1 ? text.length : line;
      return `${text.slice(0, put)}\n${copy}${text.slice(put)}`;
    }
  }
  if (at.value?.name === "FlowMapping" && text.slice(at.value.from + 1, at.value.to - 1).trim()) {
    throw new Error("The environments are written on one line, in { }. Put each on a line of its own to add another.");
  }
  const colon = text.indexOf(":", at.from) + 1;
  return `${text.slice(0, colon)}\n${fresh("  ")}${text.slice(at.value ? at.value.to : colon)}`;
}

/** A setting's list with another item, however it is written; as it is when it has the item. */
function addToList(text: string, key: string, word: string): string {
  const at = section(text, key);
  if (!at || !at.value) {
    const colon = at ? text.indexOf(":", at.from) + 1 : -1;
    return at ? `${text.slice(0, colon)} [${word}]${text.slice(colon)}` : addSetting(text, key, `${key}: [${word}]`).text;
  }
  const { value } = at;
  const items = childrenOf(value, "Item").map((i) => text.slice(i.from, i.to).trim().replace(/^["']|["']$/g, ""));
  if (items.includes(word)) return text;
  if (value.name === "FlowSequence") {
    const inside = text.slice(value.from + 1, value.to - 1).trimEnd();
    return `${text.slice(0, value.from + 1)}${inside}${inside.trim() ? ", " : ""}${word}${text.slice(value.to - 1)}`;
  }
  const pad = " ".repeat(column(text, value.from));
  const end = value.from + text.slice(value.from, value.to).trimEnd().length;
  return `${text.slice(0, end)}\n${pad}- ${word}${text.slice(end)}`;
}

/**
 * The workspace's text with a secret in it: the variable `password` read from the environment
 * variable `PASSWORD`, and hidden in what is written down.
 */
export function addSecret(text: string, name: string): string {
  const variable = name.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toUpperCase();
  const out = addToList(addToList(text, "env", variable), "secrets", name);
  const pair = `${name}: "\${env.${variable}}"`;
  const at = section(out, "vars");
  if (!at) return addSetting(out, "vars", `vars:\n  ${pair}`).text;
  if (at.value?.name === "FlowMapping") {
    const inside = out.slice(at.value.from + 1, at.value.to - 1).trim();
    return `${out.slice(0, at.value.from)}{ ${inside}${inside ? ", " : ""}${pair} }${out.slice(at.value.to)}`;
  }
  if (at.value?.name === "BlockMapping") {
    const first = childrenOf(at.value, "Pair")[0];
    const from = first?.from ?? at.value.from;
    const pad = " ".repeat(column(out, from));
    return `${out.slice(0, from)}${pair}\n${pad}${out.slice(from)}`;
  }
  const colon = out.indexOf(":", at.from) + 1;
  return `${out.slice(0, colon)}\n  ${pair}${out.slice(colon)}`;
}
