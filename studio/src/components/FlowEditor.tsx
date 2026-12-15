import { useMemo, useState } from "react";
import {
  snippetCompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
} from "@codemirror/autocomplete";
import { FileCode2, ListOrdered, PanelBottomClose, Plus } from "lucide-react";
import { scalar } from "../flow/yaml";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { AddStep } from "./AddStep";
import { StepList } from "./StepList";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { YamlEditor, type StepGutterItem } from "./YamlEditor";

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
  const { yaml, steps, results, problems, busy, running, leftOut, isShared } = studio;
  const [mode, setMode] = useState<"yaml" | "steps">("yaml");
  const [adding, setAdding] = useState(false);

  // Placed when the problems change: the editor moves them with the text meanwhile.
  const placed = useMemo(
    () => problems.map((p) => ({ line: p.line ?? (p.step === null ? 1 : (steps[p.step]?.line ?? 1)), message: p.message })),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [problems],
  );

  const gutterSteps = useMemo<StepGutterItem[]>(() => {
    const canRunOne = !busy && running;
    const canRunTo = !busy && leftOut === null && !isShared;
    const runToTitle = leftOut ?? (isShared ? "Shared steps run in a flow" : "Start afresh, and run to here");
    return steps.map((s) => {
      const r = results[s.index]?.text === s.text ? results[s.index] : undefined;
      return {
        index: s.index,
        line: s.line,
        status: r?.status,
        ms: r?.ms,
        failure: r?.failure,
        canRunOne,
        canRunTo,
        runToTitle,
      };
    });
  }, [steps, results, busy, running, leftOut, isShared]);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <FileCode2 className="h-3.5 w-3.5 text-muted-foreground" />
          {isShared ? "Shared steps" : "Flow"}
          {studio.dirty && <Badge variant="warning">Not saved</Badge>}
        </CardTitle>
        <div className="flex items-center gap-1.5">
          <div className="inline-flex h-7 items-center rounded-md bg-muted p-0.5 text-xs">
            <button
              type="button"
              onClick={() => setMode("yaml")}
              className={cn(
                "inline-flex h-6 cursor-pointer items-center gap-1 rounded-sm px-2 font-medium transition-colors",
                mode === "yaml" ? "bg-card text-foreground shadow-xs" : "text-muted-foreground hover:text-foreground",
              )}
            >
              YAML
            </button>
            <button
              type="button"
              onClick={() => setMode("steps")}
              className={cn(
                "inline-flex h-6 cursor-pointer items-center gap-1 rounded-sm px-2 font-medium transition-colors",
                mode === "steps" ? "bg-card text-foreground shadow-xs" : "text-muted-foreground hover:text-foreground",
              )}
            >
              <ListOrdered className="h-3 w-3" />
              Steps
              {steps.length > 0 && <span className="text-[11px] opacity-60">{steps.length}</span>}
            </button>
          </div>
          <Button variant="outline" size="xs" disabled={studio.path === null} onClick={() => setAdding((a) => !a)}>
            <Plus className="h-3 w-3" /> Step
          </Button>
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse">
              <PanelBottomClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      </CardHeader>

      {adding && <AddStep studio={studio} onClose={() => setAdding(false)} />}

      {mode === "yaml" ? (
        <YamlEditor
          text={yaml}
          dark={dark}
          problems={placed}
          steps={gutterSteps}
          onRunOne={studio.runOne}
          onRunTo={studio.runTo}
          complete={(ctx) => complete(studio, ctx)}
          onChange={studio.edit}
          onSave={studio.save}
        />
      ) : (
        <StepList studio={studio} />
      )}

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

      {leftOut && (
        <div className="shrink-0 border-t border-border bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
          This flow is left out: {leftOut}. You can still click steps one at a time.
        </div>
      )}
    </Card>
  );
}
