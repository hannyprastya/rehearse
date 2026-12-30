import { describe, expect, it } from "vitest";
import type { LookedStep } from "../api/types";
import { captionsOf, drawn, goingOn, momentAt, plainWords, settled, withCaption, withWords, wordsFor } from "./look";

describe("a setting", () => {
  it("is the flow's own, else the workspace's, else the style's", () => {
    expect(settled("theme", { theme: "dark" }, { theme: "light" })).toEqual({ value: "dark", by: "flow" });
    expect(settled("theme", {}, { theme: "light" })).toEqual({ value: "light", by: "workspace" });
    expect(settled("theme", {}, {})).toEqual({ value: undefined, by: null });
    // Said to be off, it is said.
    expect(settled("titleCard", { titleCard: false }, { titleCard: true }).value).toBe(false);
  });
});

describe("captions", () => {
  it("are a place alone, or a map of what differs", () => {
    expect(captionsOf({ captions: "top" })).toEqual({ at: "top" });
    expect(captionsOf({})).toEqual({});
    expect(withCaption({ captions: "top" }, "style", "bar")).toEqual({ at: "top", style: "bar" });
    expect(withCaption({ captions: { at: "top", style: "bar" } }, "style", undefined)).toBe("top");
    expect(withCaption({ captions: { style: "bar" } }, "size", 1.2)).toEqual({ style: "bar", size: 1.2 });
    expect(withCaption({ captions: "top" }, "at", undefined)).toBeUndefined();
  });
});

describe("words", () => {
  it("are changed for the guide's language, and stay in the others", () => {
    const by = { en: "All set", de: "Fertig" };
    expect(wordsFor(by, "de-DE")).toBe("Fertig");
    expect(wordsFor(by, "fr")).toBe("");
    expect(withWords(by, "de-DE", "Geschafft")).toEqual({ en: "All set", de: "Geschafft" });
    expect(withWords(by, "fr-FR", "Voilà")).toEqual({ ...by, fr: "Voilà" });
    expect(withWords({ de: "Fertig" }, "de", "")).toBeUndefined();
    expect(withWords("Done", "en-GB", "Ready")).toBe("Ready");
    expect(withWords("Done", "en-GB", "")).toBeUndefined();
  });

  it("that a run fills in, or that are the app's own, are not changed here", () => {
    expect(plainWords("Table ${n}", "en")).toBe(false);
    expect(plainWords({ t: "pay.hint" }, "en")).toBe(false);
    expect(plainWords({ en: "Card or cash" }, "en")).toBe(true);
    expect(plainWords(undefined, "en")).toBe(true);
  });
});

it("a moment stays its step's when another look moves the steps", () => {
  const step = (n: number, start: number, at: number): LookedStep => ({ n, words: "", start, at, element: true, step: n, show: {} });
  const was = [step(1, 2.5, 4), step(2, 6, 7)];
  expect([1, 2.5, 5.9, 40].map((t) => momentAt(was, t).n)).toEqual([null, 1, 1, 2]);
  // Both steps are longer now, and each is at its best later in it.
  const now = [step(1, 2.5, 5), step(2, 8, 10)];
  const on = (t: number) => goingOn(now, 12, momentAt(was, t));
  expect(on(4)).toBe(5);
  expect(on(7.5)).toBe(10.5);
  expect(on(1)).toBe(1);
  // Never in another step, nor after the end.
  expect(goingOn(was, 9, momentAt(now, 7.9))).toBeCloseTo(5.95);
  expect(goingOn(was, 9, momentAt(now, 2.5))).toBe(2.5);
  expect(on(11)).toBeCloseTo(11.95);
  expect(goingOn(now, 12, null)).toBe(5);
});

it("a drawing is followed to its end", () => {
  const guide = "pay/en";
  let d = drawn(null, { type: "guide", guide, state: "started" });
  d = drawn(d, { type: "guide", guide, state: "said", line: "rendering", wrong: false });
  expect(d).toEqual({ guide, running: true, lines: [{ text: "rendering", wrong: false }] });
  expect(drawn(d, { type: "guide", guide, state: "done" })).toMatchObject({ running: false, end: "done" });
  const failed = drawn(d, { type: "guide", guide, state: "failed", message: "no browser" });
  expect(failed.lines.at(-1)).toEqual({ text: "no browser", wrong: true });
  expect(drawn(failed, { type: "guide", guide, state: "failed", message: "no browser" }).lines).toHaveLength(2);
  // Another's lines are not this one's.
  expect(drawn(failed, { type: "guide", guide: "b/en", state: "said", line: "x", wrong: false }).lines).toHaveLength(1);
});
