/** The steps that fit an element: what each is called, and what it asks a person for. */
import type { FittingStep, Step, StepReport } from "../api/types";
import { verbOf } from "../flow/yaml";

export const WORDS: Record<string, string> = {
  setText: "Type into it",
  chooseFile: "Choose a file",
  tap: "Tap",
  doubleTap: "Double tap",
  longPress: "Press long",
  see: "Check it is there",
  notSee: "Check it is gone",
  read: "Read it into a variable",
  scroll: "Scroll it down",
};

/** The verb a person means: the one inside, for a step on the device's own screens. */
export function verbIn(s: Step): string {
  const v = verbOf(s);
  return v === "system" ? verbOf(s.system as Step) : v;
}

/** The step a click means before any other, which asks for something first: a field's text, a file field's file. */
export function askedFirst(steps: FittingStep[]): FittingStep | null {
  return steps.find((f) => ["setText", "chooseFile"].includes(verbIn(f.step))) ?? null;
}

/**
 * The step that gives a file to the chooser the app has open, once `step` was taken. A tap opens one, and the
 * next step closes it, but for its own that failed: a file that isn't there can be named anew.
 */
export function chooserAfter(
  open: FittingStep | null,
  step: Step,
  r: Pick<StepReport, "status" | "instead"> | null,
): FittingStep | null {
  if (!r) return open;
  if (r.instead) return r.instead;
  return r.status === "failed" && verbIn(step) === "chooseFile" ? open : null;
}

/** What the box says while it is empty. */
export function asks(needs: FittingStep["needs"], hint?: string): string {
  if (needs === "as") return "The variable's name, such as total";
  if (needs === "file") return "A file in the workspace, such as fixtures/import.xlsx";
  return hint || "The text to type";
}

/** Whether what is given can be the step's argument: an empty text can be, an empty file's name can't. */
export function isGiven(needs: FittingStep["needs"], given: string): boolean {
  if (needs === "as") return /^[A-Za-z_][A-Za-z0-9_]*$/.test(given);
  return needs !== "file" || given.trim() !== "";
}
