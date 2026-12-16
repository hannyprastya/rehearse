import { useState } from "react";
import { BookOpen, ChevronDown, ListChecks, ListFilter, Play, SlidersHorizontal, Square, X } from "lucide-react";
import { commandLine, summary } from "../lib/choices";
import { notifyError, notifySuccess } from "../lib/notify";
import { notInAPlan } from "../lib/plans";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Dialog } from "./Dialogs";
import { MakeGuide, RunOptions, useRunChoices, type GuideSource } from "./RunOptions";
import { GuideLinks } from "./RunResults";
import { ProgressBar, Spinner, useElapsed } from "./ui/activity";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { DialogFooter } from "./ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { Label } from "./ui/label";

/** Header actions for the Runs view: a compact Run menu (plans, all, choose), Options, and Make a guide. */
export function RunControls({ studio, flows }: { studio: Studio; flows: string[] }) {
  const { batch, plans } = studio;
  const [left, setLeft] = useState<string[]>([]);
  const [checking, setChecking] = useState(false);
  /** Every flow, steps file and plan, as `rehearse check` checks them; what is wrong is marked in the flow list. */
  async function checkAll() {
    setChecking(true);
    try {
      const found = await studio.checkAll();
      if (found.length === 0) return notifySuccess("Every flow, steps file and plan checked: no problems.");
      const files = new Set(found.flatMap((f) => (f.path ? [f.path] : f.plan ? [`plan ${f.plan}`] : [])));
      const own = found.find((f) => f.path === null && f.plan === null);
      const where = files.size > 0 ? ` in ${files.size} ${files.size === 1 ? "place" : "places"}, marked in the flow list` : "";
      notifyError(`${found.length} ${found.length === 1 ? "problem" : "problems"}${where}.${own ? ` ${own.message}` : ""}`);
    } catch (e) {
      notifyError(e instanceof Error ? e.message : String(e));
    } finally {
      setChecking(false);
    }
  }
  const picked = flows.filter((f) => !left.includes(f));
  const idle = !studio.busy && !batch?.running;
  /** Flows no plan runs: easy to forget, since no plan's button reaches them. */
  const others = notInAPlan(flows, plans);
  const [choices, setChoices] = useRunChoices();
  const [dialog, setDialog] = useState<"choose" | "options" | "guide" | null>(null);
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
    <>
      {batch?.running ? (
        <Button
          size="sm"
          variant="destructive"
          disabled={studio.stoppingBatch}
          onClick={studio.stopFlows}
          title="Stop the running flows"
        >
          {studio.stoppingBatch ? (
            <>
              <Spinner className="h-3 w-3" /> Stopping…
            </>
          ) : (
            <>
              <Square className="h-3 w-3" /> Stop
            </>
          )}
        </Button>
      ) : (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              size="sm"
              disabled={!idle || flows.length === 0}
              title="Run a plan, all flows, or choose which flows to run"
            >
              <Play className="h-3 w-3" /> Run <ChevronDown className="h-3 w-3 opacity-70" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-64">
            {plans.length > 0 && (
              <>
                <div className="px-2 py-1 text-[0.6875rem] font-medium text-muted-foreground">Plans</div>
                {plans.map((p) => (
                  <DropdownMenuItem
                    key={p.name}
                    disabled={!idle || p.problem !== null || p.flows.length === 0}
                    onSelect={() => studio.runPlan(p.name, choices)}
                    title={
                      p.problem ??
                      `Runs plan ${p.name} as saved, each flow from a fresh start: ${commandLine(choices, { plan: p.name })}`
                    }
                  >
                    <Play className="h-3 w-3 shrink-0 opacity-70" />
                    <span className="truncate font-medium">{p.name}</span>
                    <span className="ml-auto shrink-0 text-[0.6875rem] text-muted-foreground">
                      {p.problem
                        ? "can't run"
                        : `${p.flows.length} ${p.flows.length === 1 ? "flow" : "flows"}${p.environment ? ` · ${p.environment}` : ""}`}
                    </span>
                  </DropdownMenuItem>
                ))}
                {others.length > 0 && (
                  <DropdownMenuItem
                    disabled={!idle}
                    onSelect={() => studio.runFlows(others, choices)}
                    title={`Runs the flows no plan runs, as saved, each from a fresh start:\n${others.join("\n")}`}
                  >
                    <Play className="h-3 w-3 shrink-0 opacity-50" />
                    <span className="truncate text-muted-foreground">Not in a plan</span>
                    <span className="ml-auto shrink-0 text-[0.6875rem] text-muted-foreground">
                      {others.length} {others.length === 1 ? "flow" : "flows"}
                    </span>
                  </DropdownMenuItem>
                )}
                <DropdownMenuSeparator />
              </>
            )}
            <DropdownMenuItem
              disabled={!idle || flows.length === 0}
              onSelect={() => studio.runFlows(flows, choices)}
              title="Runs all flows as saved, each from a fresh start. The app running now ends first"
            >
              <Play className="h-3 w-3 shrink-0 opacity-70" />
              <span className="font-medium">All flows</span>
              <span className="ml-auto shrink-0 text-[0.6875rem] text-muted-foreground">{flows.length}</span>
            </DropdownMenuItem>
            {flows.length > 1 && (
              <DropdownMenuItem disabled={!idle} onSelect={() => setDialog("choose")}>
                <ListFilter className="h-3 w-3 shrink-0 opacity-70" />
                <span>Choose flows…</span>
              </DropdownMenuItem>
            )}
            {studio.dirty && (
              <>
                <DropdownMenuSeparator />
                <div className="px-2 py-1 text-[0.6875rem] text-muted-foreground">
                  The open flow has unsaved changes; runs use it as saved.
                </div>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
      <Label
        className="flex cursor-pointer items-center gap-1.5 px-1 text-xs font-normal text-muted-foreground"
        title="Once on, the last run (a plan, the flows picked, or one flow) starts again when a flow, steps file or the workspace file it uses is saved, here or in another editor: rehearse test --watch. Off when Studio starts: a run may take an app, a device or a model's tokens."
      >
        <Checkbox checked={studio.runAgain} onCheckedChange={(c) => studio.setRunAgain(c === true)} />
        Run again on save
      </Label>
      {!batch?.running && (
        <>
          <Button
            size="sm"
            variant="outline"
            disabled={checking}
            onClick={() => void checkAll()}
            title="Every flow, steps file and plan, as rehearse check checks them: what is wrong is marked in the flow list"
          >
            {checking ? <Spinner className="h-3 w-3" /> : <ListChecks className="h-3 w-3" />} Check all
          </Button>
          <Button
            size="sm"
            variant={chosen ? "secondary" : "outline"}
            onClick={() => setDialog("options")}
            title={
              chosen
                ? `Run options active: ${chosen}`
                : "Video, retries, tags, seed: rehearse test's options, for the runs started here"
            }
          >
            <SlidersHorizontal className="h-3 w-3" /> Options
            {chosen && <span className="h-1.5 w-1.5 rounded-full bg-indigo-500" />}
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
      {dialog === "choose" && (
        <ChooseFlows
          flows={flows}
          left={left}
          onChange={setLeft}
          onClose={() => setDialog(null)}
          onRun={() => {
            setDialog(null);
            studio.runFlows(picked, choices);
          }}
        />
      )}
      {dialog === "options" && (
        <RunOptions
          choices={choices}
          devices={{ names: studio.info?.deviceNames ?? [], attached: () => studio.client.devices().then((d) => d.attached) }}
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
            if (source.plan) studio.runPlan(source.plan, { ...choices, guide });
            else studio.runFlows(source.flows ?? [], { ...choices, guide });
          }}
        />
      )}
    </>
  );
}

/** Dialog to pick a subset of flows to run. */
function ChooseFlows({
  flows,
  left,
  onChange,
  onRun,
  onClose,
}: {
  flows: string[];
  left: string[];
  onChange: (left: string[]) => void;
  onRun: () => void;
  onClose: () => void;
}) {
  const pickedCount = flows.filter((f) => !left.includes(f)).length;
  return (
    <Dialog title="Choose flows to run" onClose={onClose}>
      <div className="space-y-3 text-xs">
        <div className="flex items-center justify-between text-muted-foreground">
          <span>
            {pickedCount} of {flows.length} selected
          </span>
          <div className="flex items-center gap-2">
            <Button type="button" variant="ghost" size="xs" onClick={() => onChange([])} disabled={pickedCount === flows.length}>
              Select all
            </Button>
            <Button type="button" variant="ghost" size="xs" onClick={() => onChange(flows)} disabled={pickedCount === 0}>
              Clear
            </Button>
          </div>
        </div>
        <div className="max-h-64 space-y-1 overflow-y-auto rounded-lg border border-border p-2.5">
          {flows.map((f) => (
            <Label key={f} className="flex min-w-0 cursor-pointer items-center gap-2 py-0.5 font-mono text-xs font-normal">
              <Checkbox
                checked={!left.includes(f)}
                onCheckedChange={(c) => onChange(c === true ? left.filter((x) => x !== f) : [...left, f])}
              />
              <span className="truncate">{f}</span>
            </Label>
          ))}
        </div>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="button" disabled={pickedCount === 0} onClick={onRun}>
            <Play className="h-3 w-3" /> Run {pickedCount} {pickedCount === 1 ? "flow" : "flows"}
          </Button>
        </DialogFooter>
      </div>
    </Dialog>
  );
}

/** Live progress strip while flows are running, or a dismissible notice when guides/errors need attention. */
export function RunBanner({ studio }: { studio: Studio }) {
  const { batch } = studio;
  const running = batch?.running === true;
  const elapsed = useElapsed(running, batch?.plan ?? "flows");
  if (!batch) return null;
  const on = studio.environments.chosen;

  if (batch.running) {
    const done = batch.flows.filter((f) => f.status).length;
    return (
      <div className="shrink-0 rounded-xl border border-indigo-500/35 bg-card px-3.5 py-2.5 text-xs shadow-xs">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-medium">
            <Spinner className="h-3.5 w-3.5 text-indigo-500" />
            <span>
              {studio.stoppingBatch ? "Stopping" : "Running"} {batch.plan ? `plan ${batch.plan}` : "flows"}
              {on && !batch.plan ? ` in ${on}` : ""}…
            </span>
          </div>
          <span className="font-mono text-[0.7rem] tabular-nums text-muted-foreground">
            {batch.total ? `${done} / ${batch.total}` : `${done} done`} · {elapsed}
          </span>
        </div>
        <ProgressBar value={done} total={batch.total} className="mt-2" />
        {batch.flows.length > 0 && (
          <div className="mt-2 max-h-32 space-y-1 overflow-y-auto">
            {batch.flows.map((f) => (
              <div key={f.file} className="flex items-start gap-2">
                {!f.status ? (
                  <Spinner className="mt-0.5 h-3 w-3 text-indigo-500" />
                ) : (
                  <span
                    className={cn(
                      "mt-1.5 h-2 w-2 shrink-0 rounded-full",
                      f.status === "passed" ? "bg-emerald-500" : "bg-rose-500",
                    )}
                  />
                )}
                <span className={cn("font-mono", !f.status && "font-medium text-foreground")}>{f.file}</span>
                <span className="min-w-0 break-words text-muted-foreground">
                  {f.status ?? "running…"}
                  {(f.attempt ?? 1) > 1 && (f.status === "passed" ? ` on try ${f.attempt}, flaky` : ` (try ${f.attempt})`)}
                  {f.ms !== undefined && ` in ${(f.ms / 1000).toFixed(1)} s`}
                  {f.message && `: ${f.message}`}
                </span>
              </div>
            ))}
          </div>
        )}
        {batch.guide && (
          <div className="mt-1.5 text-muted-foreground">Its guide's video or PDF is made once the flows are done.</div>
        )}
      </div>
    );
  }

  // Failed before producing a run folder.
  if (!batch.run && batch.said) {
    return (
      <div
        role="alert"
        className="flex shrink-0 items-start justify-between gap-3 rounded-xl border border-rose-500/30 bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-700 dark:text-rose-300"
      >
        <span className="whitespace-pre-wrap break-words">{batch.said}</span>
        <Button variant="ghost" size="icon" className="h-5 w-5 shrink-0" onClick={studio.dismissBatch} title="Dismiss">
          <X className="h-3.5 w-3.5" />
        </Button>
      </div>
    );
  }

  // Completed run: only show a compact dismissible strip when guides or extra notes were returned.
  const hasGuides = (batch.guides?.length ?? 0) > 0;
  const hasNotes = (batch.notes?.length ?? 0) > 0;
  if (!hasGuides && !hasNotes) return null;

  return (
    <div className="flex shrink-0 items-start justify-between gap-3 rounded-xl border border-border bg-card px-3.5 py-2.5 text-xs shadow-xs">
      <div className="min-w-0 space-y-1.5">
        {batch.notes?.map((line, i) => (
          <div key={i} className="whitespace-pre-wrap break-words text-muted-foreground">
            {line}
          </div>
        ))}
        {batch.guides && <GuideLinks client={studio.client} guides={batch.guides} fail={studio.fail} />}
      </div>
      <Button variant="ghost" size="icon" className="h-5 w-5 shrink-0" onClick={studio.dismissBatch} title="Dismiss">
        <X className="h-3.5 w-3.5" />
      </Button>
    </div>
  );
}
