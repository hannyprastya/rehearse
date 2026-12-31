import { useEffect, useState } from "react";
import { Crosshair, EyeOff } from "lucide-react";
import type { Json, Step } from "../api/types";
import { hasSelector, writeStep, type StepAt } from "../flow/yaml";
import type { Studio } from "../useStudio";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Checkbox } from "./ui/checkbox";
import { Label } from "./ui/label";

type Path = Array<string | number>;

/** Every value in a step that is a word, a number or a yes, and where it is. */
function leaves(v: Json, at: Path = []): Array<{ at: Path; value: string | number | boolean }> {
  if (v === null) return [];
  if (typeof v !== "object") return [{ at, value: v }];
  const inner = Array.isArray(v) ? v.map((x, i) => [i, x] as const) : Object.entries(v);
  return inner.flatMap(([k, x]) => leaves(x, [...at, k]));
}

function put(v: Json, at: Path, value: Json): Json {
  const [k, ...rest] = at;
  if (k === undefined) return value;
  if (Array.isArray(v)) return v.map((x, i) => (i === k ? put(x, rest, value) : x));
  if (v === null || typeof v !== "object") return v;
  return { ...v, [k]: put(v[k as string] ?? null, rest, value) };
}

const WORDS: Record<string, string> = {
  to: "Text to type",
  as: "Variable",
  text: "Words",
  id: "Id",
  t: "Translation key",
  role: "Role",
  index: "Which one, from 0",
  timeout: "Wait at most",
  optional: "May fail",
  on: "App",
  say: "Words in a guide",
  callout: "Guide: beside it",
  dim: "Guide: darken the rest",
  zoom: "Guide: how close",
  hold: "Guide: then hold",
};

/** A step's values as fields. What it does stays; a step of another kind is another step. */
export function StepForm({ studio, step, onClose }: { studio: Studio; step: StepAt; onClose: () => void }) {
  const [was, setWas] = useState<Step | null>(null);
  const [now, setNow] = useState<Step | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const { client } = studio;

  useEffect(() => {
    client.readStep(step.text).then(
      (s) => (setWas(s), setNow(s)),
      (e: unknown) => setProblem(e instanceof Error ? e.message : String(e)),
    );
  }, [client, step.text]);

  async function save() {
    if (!now) return;
    // Left empty, these say nothing.
    const { timeout, optional, ...rest } = now;
    const next: Step = { ...rest, ...(timeout ? { timeout } : {}), ...(optional ? { optional } : {}) };
    try {
      await client.readStep(writeStep(next));
      studio.rewrite(step.index, next);
      onClose();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  }

  const fields = now ? leaves(now).filter((f) => !["timeout", "optional"].includes(String(f.at[0]))) : [];
  const pointable = now !== null && hasSelector(now, studio.words?.selectorKeys ?? []);

  return (
    <form
      className="my-1 space-y-2 rounded-md border border-border bg-card p-2.5 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      {fields.map((f) => {
        const key = String(f.at.at(-1));
        // `tap: { id: a }` is named by `id`; `wait: 2s` by its verb.
        const label = WORDS[key] ?? key;
        const change = (v: Json) => setNow((s) => (s ? (put(s, f.at, v) as Step) : s));
        return (
          <Label key={f.at.join(".")} className="flex items-center gap-2 text-xs font-normal">
            <span className="w-32 shrink-0 truncate text-muted-foreground" title={f.at.join(" › ")}>
              {label}
            </span>
            {typeof f.value === "boolean" ? (
              <Checkbox checked={f.value} onCheckedChange={(c) => change(c === true)} />
            ) : (
              <Input
                className="h-7 text-xs"
                value={String(f.value)}
                onChange={(e) => {
                  const n = Number(e.target.value);
                  change(typeof f.value === "number" && e.target.value.trim() && !Number.isNaN(n) ? n : e.target.value);
                }}
              />
            )}
          </Label>
        );
      })}
      {now && (
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
          <Label className="flex items-center gap-2 text-xs font-normal">
            <span className="text-muted-foreground">Wait at most</span>
            <Input
              className="h-7 w-20 text-xs"
              placeholder="10s"
              value={typeof now.timeout === "string" ? now.timeout : ""}
              onChange={(e) => setNow({ ...now, timeout: e.target.value })}
            />
          </Label>
          <Label className="flex cursor-pointer items-center gap-1.5 text-xs font-normal">
            <Checkbox checked={now.optional === true} onCheckedChange={(c) => setNow({ ...now, optional: c === true })} />
            The flow goes on if it fails
          </Label>
        </div>
      )}
      {problem && <div className="whitespace-pre-wrap text-rose-600 dark:text-rose-400">{problem}</div>}
      <div className="flex flex-wrap justify-end gap-2">
        {pointable && (
          <Button
            type="button"
            size="xs"
            variant="outline"
            disabled={!studio.screen}
            onClick={() => studio.setPointing({ step: step.index })}
          >
            <Crosshair className="h-3 w-3" /> Point at another element
          </Button>
        )}
        <Button
          type="button"
          size="xs"
          variant="outline"
          className="mr-auto"
          disabled={!studio.screen}
          onClick={() => studio.setPointing({ step: step.index, cover: true })}
          title="Point at something this step's pictures are not to show, such as a customer's name: it is painted over in every guide made from now on"
        >
          <EyeOff className="h-3 w-3" /> Cover in guides
        </Button>
        <Button type="button" size="xs" variant="outline" onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" size="xs" disabled={!now || JSON.stringify(now) === JSON.stringify(was)}>
          Change
        </Button>
      </div>
    </form>
  );
}
