import type { RunChoices } from "../api/types";

/** Where the run options chosen are kept: per Studio's address, so per port. */
export const KEPT = "rehearse.studio.runChoices";

/** The options kept, as far as they are still options: what a past run's seed or a guide is, is asked each time. */
export function readChoices(text: string | null): RunChoices {
  let v: unknown;
  try {
    v = text ? JSON.parse(text) : {};
  } catch {
    return {};
  }
  if (typeof v !== "object" || v === null) return {};
  const o = v as Record<string, unknown>;
  const c: RunChoices = {};
  if (o.video === true) c.video = true;
  if (o.noAi === true) c.noAi = true;
  if (o.screenshots === "all" || o.screenshots === "failures" || o.screenshots === "none")
    c.screenshots = o.screenshots;
  if (typeof o.retries === "number" && Number.isInteger(o.retries) && o.retries >= 0) c.retries = o.retries;
  const tags = (t: unknown) =>
    Array.isArray(t) ? t.filter((x): x is string => typeof x === "string" && x !== "") : [];
  if (tags(o.includeTags).length) c.includeTags = tags(o.includeTags);
  if (tags(o.excludeTags).length) c.excludeTags = tags(o.excludeTags);
  if (typeof o.seed === "string" && /^\d+$/.test(o.seed)) c.seed = o.seed;
  return c;
}

/** `smoke, login` → `["smoke", "login"]`. */
export function tagsOf(text: string): string[] {
  return text
    .split(/[,\s]+/)
    .map((t) => t.trim())
    .filter((t) => t !== "");
}

/** What is chosen, in a few words; "" when nothing is. */
export function summary(c: RunChoices): string {
  const parts: string[] = [];
  if (c.video) parts.push("video");
  if (c.retries !== undefined) parts.push(`${c.retries} ${c.retries === 1 ? "retry" : "retries"}`);
  if (c.screenshots) parts.push(`screenshots: ${c.screenshots}`);
  if (c.includeTags?.length) parts.push(`only ${c.includeTags.join(", ")}`);
  if (c.excludeTags?.length) parts.push(`not ${c.excludeTags.join(", ")}`);
  if (c.seed) parts.push(`seed ${c.seed}`);
  if (c.noAi) parts.push("no AI");
  return parts.join(", ");
}

/** The command line that runs the same: for the button's title, so what Studio does can be done without it. */
export function commandLine(c: RunChoices, what: { plan?: string; flows?: string[] }): string {
  const g = c.guide;
  const words = [g ? "rehearse guide" : "rehearse test"];
  if (what.plan) words.push(`--plan ${what.plan}`);
  if (g) {
    if (g.format !== "md") words.push(`--format ${g.format}`);
    if (g.allSteps) words.push("--all-steps");
    if (g.crop) words.push("--crop");
    if (g.locale) words.push(`--locale ${g.locale}`);
  }
  if (c.video) words.push("--video");
  if (c.retries !== undefined) words.push(`--retries ${c.retries}`);
  if (c.screenshots) words.push(`--screenshots ${c.screenshots}`);
  if (c.includeTags?.length) words.push(`--include-tags ${c.includeTags.join(",")}`);
  if (c.excludeTags?.length) words.push(`--exclude-tags ${c.excludeTags.join(",")}`);
  if (c.seed) words.push(`--seed ${c.seed}`);
  if (c.noAi) words.push("--no-ai");
  if (what.flows) words.push(...what.flows);
  return words.join(" ");
}
