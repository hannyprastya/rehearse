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

const PLAIN = /^[A-Za-z_][A-Za-z0-9_.\-/]*$/;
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
  const parts = Object.entries(v).map(([k, x]) => `${scalar(k)}: ${value(x as Json, false)}`);
  return parts.length ? `{ ${parts.join(", ")} }` : "{}";
}

/** The keys that may sit beside a step's verb. */
const BESIDE = ["on", "timeout", "settle", "when", "label", "optional", "say"];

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
