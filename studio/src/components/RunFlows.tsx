import { useState } from "react";
import { BookOpen, Play, SlidersHorizontal, Square } from "lucide-react";
import { commandLine, summary } from "../lib/choices";
import { notInAPlan } from "../lib/plans";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Checkbox } from "./ui/checkbox";
import { Label } from "./ui/label";
import { MakeGuide, RunOptions, useRunChoices, type GuideSource } from "./RunOptions";
import { GuideLinks, RunResults } from "./RunResults";

/** Several flows run one after another, as `rehearse test` runs them: the workspace's plans, or flows picked here. */
export function RunFlows({ studio, flows }: { studio: Studio; flows: string[] }) {
  const { batch, plans } = studio;
  const [choosing, setChoosing] = useState(false);
  const [left, setLeft] = useState<string[]>([]);
  const picked = flows.filter((f) => !left.includes(f));
  const on = studio.environments.chosen;
  const idle = !studio.busy && !batch?.running;
  /** Flows no plan runs: easy to forget, since no plan's button reaches them. */
  const others = notInAPlan(flows, plans);
  const [choices, setChoices] = useRunChoices();
  const [dialog, setDialog] = useState<"options" | "guide" | null>(null);
  const chosen = summary(choices);
  /** What a guide can be made from: the plans, the flows picked here, those in no plan. */
  const sources: GuideSource[] = [
    ...plans
      .filter((p) => p.problem === null && p.flows.length > 0)
      .map((p) => ({ key: `plan:${p.name}`, label: `Plan ${p.name}`, plan: p.name })),
    ...(picked.length > 0
      ? [{ key: "picked", label: picked.length === flows.length ? "All flows" : `The ${picked.length} flows picked`, flows: picked }]
      : []),
    ...(others.length > 0 && plans.length > 0 ? [{ key: "others", label: "Flows not in a plan", flows: others }] : []),
  ];

  return (
    <Card className="shrink-0 p-3 text-sm">
      {plans.length > 0 && (
        <div className="mb-2 flex flex-wrap gap-2">
          {plans.map((p) => (
            <div
              key={p.name}
              className={cn(
                "flex min-w-0 items-center gap-2 rounded-md border border-border px-2 py-1",
                batch?.running && batch.plan === p.name && "border-indigo-500",
              )}
              title={p.problem ?? [...p.flows, ...(p.leftOut ?? [])].join("\n")}
            >
              <span className="font-medium">{p.name}</span>
              <span className="text-xs text-muted-foreground">
                {p.problem
                  ? "can't run"
                  : `${p.flows.length} flow${p.flows.length === 1 ? "" : "s"}${p.environment ? `, in ${p.environment}` : ""}`}
              </span>
              <Button
                size="sm"
                variant="outline"
                disabled={!idle || p.problem !== null || p.flows.length === 0}
                onClick={() => {
                  setChoosing(false);
                  studio.runPlan(p.name, choices);
                }}
                title={
                  p.problem ??
                  `Runs plan ${p.name} as saved, each flow from a fresh start: ${commandLine(choices, { plan: p.name })}`
                }
              >
                <Play className="h-3 w-3" /> Run
              </Button>
            </div>
          ))}
          {others.length > 0 && (
            <div
              className="flex min-w-0 items-center gap-2 rounded-md border border-dashed border-border px-2 py-1"
              title={`Flows no plan runs:\n${others.join("\n")}`}
            >
              <span className="font-medium text-muted-foreground">Not in a plan</span>
              <span className="text-xs text-muted-foreground">
                {others.length} flow{others.length === 1 ? "" : "s"}
              </span>
              <Button
                size="sm"
                variant="outline"
                disabled={!idle}
                onClick={() => {
                  setChoosing(false);
                  studio.runFlows(others, choices);
                }}
                title="Runs the flows no plan runs, as saved, each from a fresh start"
              >
                <Play className="h-3 w-3" /> Run
              </Button>
            </div>
          )}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {batch?.running ? (
          <Button size="sm" variant="destructive" onClick={studio.stopFlows} title="Stop after the step that is running">
            <Square className="h-3 w-3" /> Stop
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={studio.busy || picked.length === 0}
            onClick={() => {
              setChoosing(false);
              studio.runFlows(picked, choices);
            }}
            title="Runs them as saved, each from a fresh start. The app running now ends first"
          >
            <Play className="h-3 w-3" /> Run {picked.length === flows.length ? "all flows" : `${picked.length} of ${flows.length}`}
          </Button>
        )}
        {!batch?.running && flows.length > 1 && (
          <Button size="sm" variant="outline" onClick={() => setChoosing((c) => !c)}>
            Choose
          </Button>
        )}
        {!batch?.running && (
          <>
            <Button
              size="sm"
              variant={chosen ? "secondary" : "outline"}
              onClick={() => setDialog("options")}
              title="Video, retries, tags, seed: rehearse test's options, for the runs started here"
            >
              <SlidersHorizontal className="h-3 w-3" /> {chosen ? `Options: ${chosen}` : "Options"}
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={studio.busy || sources.length === 0}
              onClick={() => setDialog("guide")}
              title="A guide from flows that pass, as Markdown, a web page, a PDF or a video: rehearse guide"
            >
              <BookOpen className="h-3 w-3" /> Make a guide
            </Button>
          </>
        )}
        <span className="text-xs text-muted-foreground">
          {batch?.plan ? `Plan ${batch.plan}. ` : on ? `In ${on}. ` : ""}
          {studio.dirty && "The open flow has changes not saved: it runs as it was saved. "}
          {batch?.running && `${batch.flows.filter((f) => f.status).length} done.`}
        </span>
      </div>
      {choosing && (
        <div className="mt-2 grid max-h-48 grid-cols-2 gap-x-4 overflow-y-auto">
          {flows.map((f) => (
            <Label key={f} className="flex min-w-0 cursor-pointer items-center gap-2 py-0.5 font-mono text-xs font-normal">
              <Checkbox
                checked={!left.includes(f)}
                onCheckedChange={(c) => setLeft((all) => (c === true ? all.filter((x) => x !== f) : [...all, f]))}
              />
              <span className="truncate">{f}</span>
            </Label>
          ))}
        </div>
      )}
      {batch && (batch.flows.length > 0 || batch.said) && (
        <div className="mt-2 max-h-48 space-y-0.5 overflow-y-auto text-xs">
          {batch.flows.map((f) => (
            <div key={f.file} className="flex items-start gap-2">
              <span
                className={cn(
                  "mt-1.5 h-2 w-2 shrink-0 rounded-full",
                  !f.status ? "animate-pulse bg-indigo-500" : f.status === "passed" ? "bg-emerald-500" : "bg-rose-500",
                )}
              />
              <span className="font-mono">{f.file}</span>
              <span className="min-w-0 break-words text-muted-foreground">
                {f.status ?? "running"}
                {(f.attempt ?? 1) > 1 && (f.status === "passed" ? ` on try ${f.attempt}, flaky` : ` (try ${f.attempt})`)}
                {f.ms !== undefined && ` in ${(f.ms / 1000).toFixed(1)} s`}
                {f.message && `: ${f.message}`}
              </span>
            </div>
          ))}
          {batch.said && <div className="whitespace-pre-wrap pt-1 font-medium">{batch.said}</div>}
          {batch.running && batch.guide && (
            <div className="pt-1 text-muted-foreground">Its guide's video or PDF is made once the flows are done.</div>
          )}
          {!batch.running && batch.guides && (
            <GuideLinks client={studio.client} guides={batch.guides} fail={studio.fail} />
          )}
          {!batch.running && batch.run && <RunResults client={studio.client} run={batch.run} fail={studio.fail} />}
        </div>
      )}
      {dialog === "options" && (
        <RunOptions
          choices={choices}
          onClose={() => setDialog(null)}
          onSave={(c) => {
            setChoices(c);
            setDialog(null);
          }}
        />
      )}
      {dialog === "guide" && (
        <MakeGuide
          sources={sources}
          onClose={() => setDialog(null)}
          onMake={(source, guide) => {
            setDialog(null);
            setChoosing(false);
            if (source.plan) studio.runPlan(source.plan, { ...choices, guide });
            else studio.runFlows(source.flows ?? [], { ...choices, guide });
          }}
        />
      )}
    </Card>
  );
}
