import { useEffect, useMemo, useState } from "react";
import { ExternalLink, RotateCcw } from "lucide-react";
import { Panel, PanelGroup, PanelResizeHandle } from "react-resizable-panels";
import type { StudioClient } from "../api/client";
import type { FlakyStep, PastRun, PastRunFull, PastStep } from "../api/types";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { RunBanner } from "./RunFlows";
import { RunResults } from "./RunResults";
import { Spinner } from "./ui/activity";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Checkbox } from "./ui/checkbox";
import { Glide } from "./ui/glide";
import { Label } from "./ui/label";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;

const when = (time: string) => {
  const d = new Date(time);
  return Number.isNaN(d.getTime()) ? time : d.toLocaleString();
};

const whenShort = (time: string) => {
  const d = new Date(time);
  if (Number.isNaN(d.getTime())) return time;
  return d.toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
};

export type RunsState = ReturnType<typeof useRuns>;

/** Past runs and flaky steps, shared between the Runs sidebar and the 2-pane inspector. */
export function useRuns(client: StudioClient, active: boolean, batchRun?: string) {
  const [runs, setRuns] = useState<PastRun[] | null>(null);
  const [flaky, setFlaky] = useState<FlakyStep[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [full, setFull] = useState<PastRunFull | null>(null);
  const [loadingRun, setLoadingRun] = useState(false);
  const [step, setStep] = useState<PastStep | null>(null);
  const [sessions, setSessions] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!active) return;
    let current = true;
    const fail = (e: unknown) => current && setProblem(e instanceof Error ? e.message : String(e));
    Promise.all([client.runs(), client.flaky()]).then(([r, f]) => {
      if (!current) return;
      setProblem(null);
      setRuns(r);
      setFlaky(f);
      setChosen((prev) => {
        if (batchRun && r.some((x) => x.run === batchRun)) return batchRun;
        if (prev && r.some((x) => x.run === prev)) return prev;
        return r.find((x) => !x.session)?.run ?? null;
      });
    }, fail);
    // Read again once a run started here is over: it is the newest.
    return () => {
      current = false;
    };
  }, [client, active, batchRun]);

  useEffect(() => {
    if (!active || !chosen) {
      setFull(null);
      setStep(null);
      setLoadingRun(false);
      return;
    }
    let current = true;
    setLoadingRun(true);
    client.run(chosen).then(
      (d) => {
        if (!current) return;
        setFull(d);
        setLoadingRun(false);
        const all = d.flows.flatMap((f) => f.steps);
        setStep(all.find((s) => s.status === "failed") ?? all[0] ?? null);
      },
      (e: unknown) => {
        if (!current) return;
        setLoadingRun(false);
        setProblem(e instanceof Error ? e.message : String(e));
      },
    );
    return () => {
      current = false;
    };
  }, [client, active, chosen]);

  // A session's steps were taken by hand, so they say nothing of how the flows do.
  const tests = useMemo(() => (runs ?? []).filter((r) => !r.session), [runs]);
  const shown = sessions ? (runs ?? []) : tests;
  const passed = tests.reduce((n, r) => n + r.passed, 0);
  const all = tests.reduce((n, r) => n + r.passed + r.failed, 0);
  const passRate = all > 0 ? Math.round((passed / all) * 100) : null;
  const summary = runs?.find((r) => r.run === chosen) ?? null;

  return {
    runs,
    flaky,
    chosen,
    setChosen,
    full,
    loadingRun,
    step,
    setStep,
    sessions,
    setSessions,
    problem,
    tests,
    shown,
    passed,
    all,
    passRate,
    summary,
  };
}

/** Contextual sidebar content shown in place of the Flows tree while viewing Runs. */
export function RunsSidebar({
  history,
  flows,
  onOpenFlow,
}: {
  history: RunsState;
  flows: string[];
  onOpenFlow: (path: string) => void;
}) {
  const { runs, flaky, chosen, setChosen, sessions, setSessions, shown, tests, passed, all, passRate } = history;
  const [tab, setTab] = useState<"runs" | "flaky">("runs");
  const activeTab = flaky.length > 0 ? tab : "runs";

  const statsTitle =
    runs === null
      ? "Reading past runs…"
      : all === 0
        ? "No runs yet."
        : `${tests.length} run${tests.length === 1 ? "" : "s"}: ${passed} of ${all} flows passed (${passRate}%).`;

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2 px-1">
        <span className="text-xs font-medium text-muted-foreground" title={statsTitle}>
          Past runs
        </span>
        {runs !== null && (
          <span className="text-[0.6875rem] tabular-nums text-muted-foreground" title={statsTitle}>
            {shown.length}
          </span>
        )}
      </div>

      {flaky.length > 0 && (
        <Tabs value={activeTab} onValueChange={(v) => setTab(v as "runs" | "flaky")} className="px-0.5">
          <TabsList className="h-7 w-full">
            <TabsTrigger value="runs" className="flex-1 py-0.5">
              Runs
            </TabsTrigger>
            <TabsTrigger value="flaky" className="flex-1 py-0.5">
              Flaky ({flaky.length})
            </TabsTrigger>
          </TabsList>
        </Tabs>
      )}

      {activeTab === "runs" ? (
        <>
          <Label className="flex cursor-pointer items-center gap-1.5 px-1 text-xs font-normal text-muted-foreground">
            <Checkbox checked={sessions} onCheckedChange={(c) => setSessions(c === true)} /> Show sessions too
          </Label>
          <div className="relative space-y-0.5">
            <Glide to="[data-on=true]" className="rounded-md bg-sidebar-accent" />
            {runs === null && (
              <div className="flex items-center gap-2 px-2 py-2 text-xs text-muted-foreground">
                <Spinner className="h-3 w-3 text-indigo-500" /> Reading past runs…
              </div>
            )}
            {runs !== null && shown.length === 0 && (
              <div className="px-2 py-2 text-xs text-muted-foreground">
                No runs yet. Use <span className="font-medium text-foreground">Run</span> above or{" "}
                <code className="font-mono">rehearse test</code>.
              </div>
            )}
            {shown.map((r) => {
              const selected = r.run === chosen;
              const meta = [r.plan, r.environment, r.platform, seconds(r.durationMs)].filter(Boolean).join(" · ");
              return (
                <button
                  type="button"
                  key={r.run}
                  data-on={selected}
                  onClick={() => setChosen(r.run)}
                  title={`${when(r.time)}\n${meta}`}
                  className={cn(
                    "relative block w-full cursor-pointer rounded-md px-2 py-1.5 text-left transition-colors",
                    selected
                      ? "text-sidebar-accent-foreground"
                      : "text-sidebar-foreground/90 hover:bg-sidebar-accent/60",
                  )}
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <span className={cn("truncate text-xs", selected ? "font-medium" : "font-normal")}>
                      {whenShort(r.time)}
                    </span>
                    {r.session ? (
                      <Badge variant="outline" className="shrink-0 px-1.5 py-0 text-[0.65rem]">
                        session
                      </Badge>
                    ) : (
                      <Badge
                        variant={r.failed === 0 ? "success" : "destructive"}
                        className="shrink-0 px-1.5 py-0 text-[0.65rem]"
                      >
                        {r.failed === 0 ? `${r.passed} passed` : `${r.failed} failed`}
                        {r.flaky ? `, ${r.flaky} flaky` : ""}
                      </Badge>
                    )}
                  </div>
                  <div className="mt-0.5 truncate text-[0.7rem] text-muted-foreground">{meta}</div>
                </button>
              );
            })}
          </div>
        </>
      ) : (
        <div className="space-y-2">
          {flaky.map((f) => (
            <div
              key={`${f.file}${f.platform}${f.environment}${f.step.join(".")}${f.text}`}
              className="rounded-lg border border-sidebar-border bg-background/40 p-2 text-xs"
            >
              <div className="flex items-center justify-between gap-1.5">
                <span className="truncate font-medium">{f.flow}</span>
                {flows.includes(f.file) && (
                  <Button variant="ghost" size="xs" className="h-5 px-1.5" onClick={() => onOpenFlow(f.file)}>
                    <ExternalLink className="h-3 w-3" />
                  </Button>
                )}
              </div>
              <div className="mt-1 break-words font-mono text-[0.72rem]">{f.text}</div>
              <div className="mt-1 text-[0.7rem] text-muted-foreground">
                {f.environment ? `${f.environment}, ${f.platform}` : f.platform} · failed {f.failed}/{f.failed + f.passed}
              </div>
              <div className="mt-1.5 flex flex-wrap gap-1">
                {f.results.slice(-24).map((ok, i) => (
                  <span
                    key={i}
                    title={ok ? "passed" : "failed"}
                    className={cn("h-2 w-2 rounded-[2px]", ok ? "bg-emerald-500" : "bg-rose-500")}
                  />
                ))}
              </div>
              {f.failure && <div className="mt-1.5 break-words text-[0.7rem] text-rose-600 dark:text-rose-400">{f.failure}</div>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

interface Props {
  client: StudioClient;
  studio: Studio;
  history: RunsState;
  flows: string[];
  onOpenFlow: (path: string) => void;
  onLook: (guide: string) => void;
}

/** Two-pane inspector for the selected run: Flows & steps on the left, Step detail on the right. */
export function HistoryView({ client, studio, history, flows, onOpenFlow, onLook }: Props) {
  const { runs, full, loadingRun, step, setStep, problem, summary } = history;

  /** The flows a past run ran that are still here to run again. */
  const again = summary ? summary.files.filter((f) => flows.includes(f)) : [];
  const runAgain = () => {
    if (!summary) return;
    if (summary.plan) studio.runPlan(summary.plan, { seedOf: summary.run });
    else studio.runFlows(again, { seedOf: summary.run });
  };

  const openFlow = (file: string) =>
    flows.includes(file) && (
      <Button variant="outline" size="xs" onClick={() => onOpenFlow(file)}>
        <ExternalLink className="h-3 w-3" /> Open
      </Button>
    );

  return (
    <main className="enter flex min-h-0 flex-1 flex-col gap-2.5 p-3">
      {problem && <div className="shrink-0 text-xs text-rose-600 dark:text-rose-400">{problem}</div>}
      <RunBanner studio={studio} onLook={onLook} />

      <PanelGroup direction="horizontal" className="min-h-0 flex-1">
        <Panel defaultSize={54} minSize={30}>
          <Card className="flex h-full flex-col overflow-hidden">
            <CardHeader className="gap-2">
              <div className="flex min-w-0 items-center gap-2">
                <CardTitle className="shrink-0">Flows and steps</CardTitle>
                {loadingRun ? (
                  <span className="flex items-center gap-1.5 text-xs text-indigo-600 dark:text-indigo-400">
                    <Spinner className="h-3 w-3 text-indigo-500" /> Loading…
                  </span>
                ) : (
                  full && <span className="truncate font-mono text-xs text-muted-foreground">{full.run}</span>
                )}
              </div>
              {full && (
                <div className="flex shrink-0 items-center gap-1.5">
                  <RunResults client={client} run={full.run} fail={studio.fail} />
                  {summary && !summary.session && (
                    <Button
                      size="xs"
                      variant="outline"
                      disabled={studio.busy || (!summary.plan && again.length === 0)}
                      onClick={runAgain}
                      title={`Run these flows again with the same seed, so random.* makes the same data: rehearse test --seed ${summary.seed}`}
                    >
                      <RotateCcw className="h-3 w-3" /> Run again
                    </Button>
                  )}
                </div>
              )}
            </CardHeader>
            <div className={cn("min-h-0 flex-1 space-y-5 overflow-y-auto p-3.5 transition-opacity", loadingRun && "opacity-50")}>
              {runs === null && (
                <div className="flex items-center gap-2 text-xs text-muted-foreground">
                  <Spinner className="h-3.5 w-3.5 text-indigo-500" /> Reading past runs…
                </div>
              )}
              {runs !== null && !full && (
                <div className="text-xs text-muted-foreground">
                  {runs.length === 0
                    ? "No runs yet. Pick a plan from Run above, or run `rehearse test`."
                    : "Select a run in the sidebar to inspect its flows and steps."}
                </div>
              )}
              {full?.flows.map((f) => (
                <div key={`${full.run} ${f.index}`} className="enter space-y-1.5">
                  <div className="flex items-center justify-between gap-2 text-xs">
                    <span className="flex min-w-0 items-center gap-2">
                      <Badge variant={f.status === "passed" ? "success" : "destructive"}>{f.status ?? "unfinished"}</Badge>
                      <span className="truncate font-medium">{f.name}</span>
                    </span>
                    {openFlow(f.file)}
                  </div>
                  {f.videos?.map((v) => <FlowVideo key={v} client={client} run={full.run} path={v} />)}
                  {f.failure && f.steps.every((s) => s.status !== "failed") && (
                    <div className="whitespace-pre-wrap text-xs text-rose-600 dark:text-rose-400">
                      {f.failure.message}
                      {f.failure.said?.map((l, i) => (
                        <div key={i} className="mt-1 break-words font-mono">
                          it said: {l}
                        </div>
                      ))}
                    </div>
                  )}
                  <div className="overflow-hidden rounded-lg border border-border">
                    {f.steps.map((s) => (
                      <Button
                        variant="ghost"
                        key={s.step.join(".")}
                        onClick={() => setStep(s)}
                        className={cn(
                          "h-auto w-full items-start justify-start gap-2 rounded-none border-b border-border px-3 py-1.5 text-left font-mono text-xs font-normal whitespace-normal last:border-0 hover:bg-accent/60",
                          step === s && "bg-accent",
                        )}
                      >
                        <span
                          title={s.status}
                          className={cn(
                            "mt-1 h-2 w-2 shrink-0 rounded-full",
                            {
                              passed: "bg-emerald-500",
                              failed: "bg-rose-500",
                              warned: "bg-amber-500",
                              skipped: "bg-muted-foreground/35",
                            }[s.status ?? "skipped"],
                          )}
                        />
                        <span className="min-w-0 flex-1 break-words">
                          {s.step.join(".")}. {s.text}
                        </span>
                        <span className="shrink-0 tabular-nums text-muted-foreground">{s.durationMs} ms</span>
                      </Button>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </Card>
        </Panel>

        <PanelResizeHandle className="resize-handle" />

        <Panel defaultSize={46} minSize={26}>
          <Card className="flex h-full flex-col overflow-hidden">
            <CardHeader>
              <CardTitle>The step</CardTitle>
              {step && (
                <div className="flex items-center gap-2">
                  {step.status && (
                    <Badge
                      variant={
                        step.status === "passed"
                          ? "success"
                          : step.status === "failed"
                            ? "destructive"
                            : step.status === "warned"
                              ? "warning"
                              : "outline"
                      }
                    >
                      {step.status}
                    </Badge>
                  )}
                  <span className="font-mono text-xs tabular-nums text-muted-foreground">{step.durationMs} ms</span>
                </div>
              )}
            </CardHeader>
            <div className="min-h-0 flex-1 overflow-y-auto p-3.5">
              {full && step ? (
                <StepDetail key={`${full.run} ${step.step.join(".")} ${step.text}`} client={client} run={full.run} step={step} />
              ) : (
                <div className="text-xs text-muted-foreground">Select a step to inspect its screenshot, logs, and screen elements.</div>
              )}
            </div>
          </Card>
        </Panel>
      </PanelGroup>
    </main>
  );
}

/** A flow's recording, played here. */
function FlowVideo({ client, run, path }: { client: StudioClient; run: string; path: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let made: string | null = null;
    let over = false;
    client.runFile(run, path).then(
      (b) => {
        if (over) return;
        made = URL.createObjectURL(new Blob([b], { type: "video/mp4" }));
        setUrl(made);
      },
      (e: unknown) => !over && setProblem(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      over = true;
      if (made) URL.revokeObjectURL(made);
    };
  }, [client, run, path]);
  if (problem)
    return (
      <div className="text-xs text-rose-600 dark:text-rose-400">
        {path}: {problem}
      </div>
    );
  if (!url)
    return (
      <div className="flex items-center gap-2 text-xs text-muted-foreground">
        <Spinner className="h-3 w-3 text-indigo-500" /> Loading video…
      </div>
    );
  return <video controls preload="metadata" src={url} className="max-h-[360px] max-w-full rounded-md border border-border" />;
}

interface TreeFile {
  elements?: Array<{ role?: string; label?: string; value?: string; id?: string; hidden?: boolean }>;
}

/** What a step's run left behind: its failure, the screen then, its log, and the elements there were. */
function StepDetail({ client, run, step }: { client: StudioClient; run: string; step: PastStep }) {
  const [picture, setPicture] = useState<string | null>(null);
  const [tree, setTree] = useState<string[]>([]);
  const files = step.files ?? [];
  const image = step.screenshot ?? files.find((f) => f.endsWith(".png"));
  const treeFile = files.find((f) => f.endsWith("tree.json"));

  useEffect(() => {
    let url: string | null = null;
    let over = false;
    if (image) {
      client.runFile(run, image).then(
        (b) => {
          if (over) return;
          url = URL.createObjectURL(b);
          setPicture(url);
        },
        () => {},
      );
    }
    if (treeFile) {
      client
        .runFile(run, treeFile)
        .then((b) => b.text())
        .then((t) => {
          const found = (JSON.parse(t) as TreeFile).elements ?? [];
          const lines = found
            .filter((e) => !e.hidden && (e.label || e.id || e.value))
            .map((e) =>
              [e.role, e.label && JSON.stringify(e.label), e.value && `value=${JSON.stringify(e.value)}`, e.id && `id=${e.id}`]
                .filter(Boolean)
                .join(" "),
            );
          if (!over) setTree(lines);
        })
        .catch(() => {});
    }
    return () => {
      over = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [client, run, image, treeFile]);

  return (
    <div className="enter space-y-3 text-xs">
      <div className="break-words font-mono">{step.text}</div>
      {step.failure && (
        <div className="whitespace-pre-wrap break-words rounded-md border border-rose-500/25 bg-rose-500/10 p-2 text-rose-700 dark:text-rose-300">
          {step.failure.message}
          {step.failure.nearest?.map((n) => (
            <div key={n} className="mt-1 font-mono text-xs">
              nearest: {n}
            </div>
          ))}
        </div>
      )}
      {picture && <img src={picture} alt="The screen at this step" className="enter-pop max-h-[600px] max-w-full rounded-md border border-border" />}
      {(step.logs?.length ?? 0) > 0 && (
        <div>
          <div className="mb-1 font-medium">Log</div>
          <pre className="whitespace-pre-wrap break-words rounded-md border border-border bg-muted/40 p-2 font-mono text-xs">
            {step.logs?.join("\n")}
          </pre>
        </div>
      )}
      {tree.length > 0 && (
        <div>
          <div className="mb-1 font-medium">On the screen</div>
          <pre className="whitespace-pre-wrap break-words rounded-md border border-border bg-muted/40 p-2 font-mono text-xs">
            {tree.join("\n")}
          </pre>
        </div>
      )}
      {!image && !step.failure && (step.logs?.length ?? 0) === 0 && (
        <div className="text-muted-foreground">Nothing more was kept for this step.</div>
      )}
    </div>
  );
}
