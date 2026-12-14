import { useMemo } from "react";
import {
  snippetCompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { FileCode2, PanelBottomClose, Play, SkipForward } from "lucide-react";
import { scalar } from "../flow/yaml";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { YamlEditor } from "./YamlEditor";

/** What a verb's value looks like, for those most often typed by hand. */
const SHAPES: Record<string, string> = {
  tap: "tap: { id: ${} }",
  doubleTap: "doubleTap: { id: ${} }",
  longPress: "longPress: { id: ${} }",
  setText: 'setText: { id: ${}, to: "${}" }',
  type: 'type: "${}"',
  key: "key: ${enter}",
  see: "see: { text: ${} }",
  notSee: "notSee: { text: ${} }",
  read: "read: { id: ${}, as: ${value} }",
  scroll: "scroll: { until: { text: ${} } }",
  swipe: "swipe: ${left}",
  wait: "wait: ${1s}",
  network: "network: ${offline}",
};

/**
 * Whether an app's own words may be offered as they are: a flow runs `${…}`, and
 * reads `/…/` as a pattern. The core keeps the same from the selectors it writes.
 */
const plain = (s: string) => !s.includes("${") && !(s.length >= 2 && s.startsWith("/") && s.endsWith("/"));

/** What can come next where the cursor is: a verb, a selector's key, or what is on the screen now. */
function complete(studio: Studio, ctx: CompletionContext): CompletionResult | null {
  const line = ctx.state.doc.lineAt(ctx.pos);
  const before = line.text.slice(0, ctx.pos - line.from);
  const word = ctx.matchBefore(/[a-zA-Z0-9_.-]*/);
  const from = word ? word.from : ctx.pos;

  if (before.includes("{") && !before.includes("}")) {
    const live = studio.screen?.elements ?? [];
    if (/\bid:\s*[\w.-]*$/.test(before)) {
      const opts: Completion[] = live
        .filter((e) => e.id && plain(e.id))
        .map((e) => ({
          label: e.id as string,
          apply: scalar(e.id as string),
          type: "variable",
          detail: `${e.role} ${e.label ? `"${e.label}"` : ""}`,
        }));
      return { from, options: opts };
    }
    if (/\bt:\s*[\w.-]*$/.test(before)) {
      const opts: Completion[] = live
        .filter((e) => e.t && plain(e.t))
        .map((e) => ({
          label: e.t as string,
          apply: scalar(e.t as string),
          type: "constant",
          detail: e.label ?? e.role,
        }));
      return { from, options: opts };
    }
    if (/\btext:\s*[^,{}]*$/.test(before)) {
      const at = line.from + before.lastIndexOf("text:") + 5;
      const start = at + (before.slice(at - line.from).match(/^\s*/)?.[0].length ?? 0);
      const words = [...new Set(live.flatMap((e) => e.label?.split("\n")[0].trim() || []))].filter(plain);
      return { from: start, options: words.map((w) => ({ label: w, apply: scalar(w), type: "text" })) };
    }
    if (/[{,]\s*\w*$/.test(before)) {
      const keys = studio.words?.selectorKeys ?? [];
      return { from, options: keys.map((k) => ({ label: k, apply: `${k}: `, type: "property" })) };
    }
    return null;
  }

  if (/^\s*-\s+[a-zA-Z]*$/.test(before)) {
    const verbs = studio.words?.verbs ?? [];
    const options: Completion[] = verbs.map((v) => {
      const c: Completion = { label: v.name, type: "keyword", detail: v.detail ?? undefined };
      return SHAPES[v.name] ? snippetCompletion(SHAPES[v.name], c) : { ...c, apply: `${v.name}: ` };
    });
    return { from, options };
  }
  return null;
}

interface Props {
  studio: Studio;
  dark: boolean;
  onCollapse?: () => void;
}

export function FlowEditor({ studio, dark, onCollapse }: Props) {
  const { yaml, steps, problems, results } = studio;
  // Placed when the problems change: the editor moves them with the text meanwhile.
  const placed = useMemo(
    () => problems.map((p) => ({ line: p.line ?? (p.step === null ? 1 : (steps[p.step]?.line ?? 1)), message: p.message })),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [problems],
  );

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <FileCode2 className="h-3.5 w-3.5 text-muted-foreground" />
          Flow
          {studio.dirty && <Badge variant="warning">Not saved</Badge>}
        </CardTitle>
        {onCollapse && (
          <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse">
            <PanelBottomClose className="h-3.5 w-3.5" />
          </Button>
        )}
      </CardHeader>

      <YamlEditor
        text={yaml}
        dark={dark}
        problems={placed}
        complete={(ctx) => complete(studio, ctx)}
        onChange={studio.edit}
        onSave={studio.save}
      />

      {problems.length > 0 && (
        <div className="max-h-20 shrink-0 overflow-y-auto border-t border-border bg-rose-500/10 px-3 py-2 text-xs text-rose-700 dark:text-rose-300">
          {problems.map((p, i) => (
            <div key={i}>
              {p.line !== null && `Line ${p.line}: `}
              {p.line === null && p.step !== null && `Step ${p.step + 1}: `}
              {p.message}
            </div>
          ))}
        </div>
      )}

      {studio.leftOut && (
        <div className="shrink-0 border-t border-border bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
          This flow is left out: {studio.leftOut}. You can still click steps one at a time.
        </div>
      )}

      <div className="max-h-[38%] shrink-0 overflow-y-auto border-t border-border bg-muted/30 p-2">
        {steps.length === 0 ? (
          <div className="px-1.5 py-1 text-xs text-muted-foreground">
            No steps yet. Click an element on the screen to add the first.
          </div>
        ) : (
          steps.map((s) => {
            const r = results[s.index]?.text === s.text ? results[s.index] : undefined;
            return (
              <div key={s.index} className="rounded-md px-2 py-0.5 hover:bg-accent">
                <div className="flex items-center justify-between gap-2 font-mono text-xs">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      title={r?.status ?? "not run"}
                      className={cn(
                        "h-2 w-2 shrink-0 rounded-full bg-muted-foreground/35",
                        r?.status === "running" && "animate-pulse bg-indigo-500",
                        r?.status === "passed" && "bg-emerald-500",
                        r?.status === "failed" && "bg-rose-500",
                        r?.status === "warned" && "bg-amber-500",
                      )}
                    />
                    <span className="w-5 shrink-0 text-right text-muted-foreground">{s.index + 1}</span>
                    <span className="truncate" title={s.text}>
                      {s.text.replace(/\s*\n\s*/g, "  ")}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-0.5">
                    {r?.ms !== undefined && <span className="mr-1 text-xs text-muted-foreground">{r.ms} ms</span>}
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={studio.busy || !studio.running}
                      onClick={() => studio.runOne(s.index)}
                      title="Run this step, on the screen as it is"
                    >
                      <Play className="h-3 w-3" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={studio.busy || studio.leftOut !== null}
                      onClick={() => studio.runTo(s.index)}
                      title={studio.leftOut ?? "Start afresh, and run to here"}
                    >
                      <SkipForward className="h-3 w-3" />
                    </Button>
                  </div>
                </div>
                {r?.failure && (
                  <div className="mb-1 ml-9 whitespace-pre-wrap break-words text-xs text-rose-600 dark:text-rose-400">
                    {r.failure.message}
                    {r.failure.nearest?.map((n) => (
                      <div key={n} className="font-mono text-muted-foreground">
                        nearest: {n}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </Card>
  );
}
