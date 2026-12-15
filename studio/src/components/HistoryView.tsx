import { useEffect, useMemo, useState } from "react";
import { ExternalLink, RotateCcw } from "lucide-react";
import type { StudioClient } from "../api/client";
import type { FlakyStep, PastRun, PastRunFull, PastStep } from "../api/types";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { RunFlows } from "./RunFlows";
import { RunResults } from "./RunResults";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Checkbox } from "./ui/checkbox";
import { Label } from "./ui/label";

interface Props {
  client: StudioClient;
  studio: Studio;
  flows: string[];
  onOpenFlow: (path: string) => void;
}

const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
const when = (time: string) => {
  const d = new Date(time);
  return Number.isNaN(d.getTime()) ? time : d.toLocaleString();
};

export function HistoryView({ client, studio, flows, onOpenFlow }: Props) {
  const { batch } = studio;
  const [runs, setRuns] = useState<PastRun[] | null>(null);
  const [flaky, setFlaky] = useState<FlakyStep[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [full, setFull] = useState<PastRunFull | null>(null);
  const [step, setStep] = useState<PastStep | null>(null);
  const [sessions, setSessions] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    const fail = (e: unknown) => setProblem(e instanceof Error ? e.message : String(e));
    Promise.all([client.runs(), client.flaky()]).then(([r, f]) => {
      setRuns(r);
      setFlaky(f);
      setChosen(r.find((x) => !x.session)?.run ?? null);
    }, fail);
    // Read again once a run started here is over: it is the newest.
  }, [client, batch?.run]);

  useEffect(() => {
    if (!chosen) return;
    let current = true;
    client.run(chosen).then(
      (d) => {
        if (!current) return;
        setFull(d);
        const all = d.flows.flatMap((f) => f.steps);
        setStep(all.find((s) => s.status === "failed") ?? all[0] ?? null);
      },
      (e: unknown) => current && setProblem(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      current = false;
    };
  }, [client, chosen]);

  // A session's steps were taken by hand, so they say nothing of how the flows do.
  const tests = useMemo(() => (runs ?? []).filter((r) => !r.session), [runs]);
  const shown = sessions ? (runs ?? []) : tests;
  const passed = tests.reduce((n, r) => n + r.passed, 0);
  const all = tests.reduce((n, r) => n + r.passed + r.failed, 0);

  const summary = runs?.find((r) => r.run === chosen);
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
    <div className="flex min-h-0 flex-1 flex-col gap-3 p-3">
      {problem && <div className="text-xs text-rose-600 dark:text-rose-400">{problem}</div>}
      <div className="flex shrink-0 items-center justify-between text-xs text-muted-foreground">
        <span>
          {runs === null
            ? "Reading past runs…"
            : all === 0
              ? "No runs yet. `rehearse test` adds them here."
              : `${tests.length} run${tests.length === 1 ? "" : "s"}: ${passed} of ${all} flows passed (${Math.round((passed / all) * 100)}%).`}
        </span>
        <Label className="flex cursor-pointer items-center gap-1.5 font-normal">
          <Checkbox checked={sessions} onCheckedChange={(c) => setSessions(c === true)} /> Show sessions too
        </Label>
      </div>

      <RunFlows studio={studio} flows={flows} />

      <div className="grid min-h-0 flex-1 grid-cols-[18rem_1fr_minmax(260px,32%)] gap-3">
        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>Runs</CardTitle>
          </CardHeader>
          <div className="min-h-0 flex-1 space-y-1.5 overflow-y-auto p-2.5">
            {shown.map((r) => (
              <Button
                variant="ghost"
                key={r.run}
                onClick={() => setChosen(r.run)}
                className={cn(
                  "block h-auto w-full whitespace-normal rounded-lg border border-border p-2.5 text-left text-xs font-normal hover:bg-accent/60",
                  r.run === chosen && "border-foreground/30 bg-accent",
                )}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-medium">{when(r.time)}</span>
                  {r.session ? (
                    <Badge variant="outline">session</Badge>
                  ) : (
                    <Badge variant={r.failed === 0 ? "success" : "destructive"}>
                      {r.failed === 0 ? `${r.passed} passed` : `${r.failed} failed`}
                      {r.flaky ? `, ${r.flaky} flaky` : ""}
                    </Badge>
                  )}
                </div>
                <div className="mt-1 text-muted-foreground">
                  {r.plan && `plan ${r.plan}, `}
                  {r.environment && `${r.environment}, `}
                  {r.platform}, {seconds(r.durationMs)}
                </div>
              </Button>
            ))}
            {flaky.length > 0 && <div className="pt-3 text-xs font-medium">Steps that pass only sometimes</div>}
            {flaky.map((f) => (
              <div key={`${f.file}${f.platform}${f.environment}${f.step.join(".")}${f.text}`} className="rounded-lg border border-border p-2.5 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="truncate text-xs font-medium">{f.flow}</span>
                  {openFlow(f.file)}
                </div>
                <div className="mt-1 break-words font-mono">{f.text}</div>
                <div className="mt-1 text-muted-foreground">
                  On {f.environment ? `${f.environment}, ${f.platform}` : f.platform}, failed {f.failed} of {f.failed + f.passed} times
                </div>
                <div className="mt-1.5 flex flex-wrap gap-1">
                  {f.results.slice(-24).map((ok, i) => (
                    <span key={i} title={ok ? "passed" : "failed"} className={cn("h-2.5 w-2.5 rounded-[3px]", ok ? "bg-emerald-500" : "bg-rose-500")} />
                  ))}
                </div>
                {f.failure && <div className="mt-1.5 break-words text-rose-600 dark:text-rose-400">{f.failure}</div>}
              </div>
            ))}
          </div>
        </Card>

        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>Flows and steps</CardTitle>
            {full && <span className="truncate font-mono text-xs text-muted-foreground">{full.run}</span>}
          </CardHeader>
          {full && (
            <div className="flex flex-wrap items-center gap-1.5 border-b border-border px-3 py-2">
              <RunResults client={client} run={full.run} fail={studio.fail} />
              {summary && !summary.session && (
                <Button
                  size="xs"
                  variant="outline"
                  disabled={studio.busy || (!summary.plan && again.length === 0)}
                  onClick={runAgain}
                  title={`Its flows again with its seed, so random.* makes the same data: rehearse test --seed ${summary.seed}`}
                >
                  <RotateCcw className="h-3 w-3" /> Run again, same data
                </Button>
              )}
            </div>
          )}
          <div className="min-h-0 flex-1 space-y-5 overflow-y-auto p-3">
            {full?.flows.map((f) => (
              <div key={f.index} className="space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-xs">
                  <span className="flex min-w-0 items-center gap-2">
                    <Badge variant={f.status === "passed" ? "success" : "destructive"}>{f.status ?? "unfinished"}</Badge>
                    <span className="truncate font-medium">{f.name}</span>
                  </span>
                  {openFlow(f.file)}
                </div>
                {f.videos?.map((v) => <FlowVideo key={v} client={client} run={full.run} path={v} />)}
                {f.failure && f.steps.every((s) => s.status !== "failed") && (
                  <div className="whitespace-pre-wrap text-xs text-rose-600 dark:text-rose-400">{f.failure.message}</div>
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
                          { passed: "bg-emerald-500", failed: "bg-rose-500", warned: "bg-amber-500", skipped: "bg-muted-foreground/35" }[
                            s.status ?? "skipped"
                          ],
                        )}
                      />
                      <span className="min-w-0 flex-1 break-words">
                        {s.step.join(".")}. {s.text}
                      </span>
                      <span className="shrink-0 text-muted-foreground">{s.durationMs} ms</span>
                    </Button>
                  ))}
                </div>
              </div>
            ))}
          </div>
        </Card>

        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>The step</CardTitle>
          </CardHeader>
          <div className="min-h-0 flex-1 overflow-y-auto p-3">
            {full && step && <StepDetail key={`${full.run} ${step.step.join(".")} ${step.text}`} client={client} run={full.run} step={step} />}
          </div>
        </Card>
      </div>
    </div>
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
  if (!url) return <div className="text-xs text-muted-foreground">Loading its video…</div>;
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
            .map((e) => [e.role, e.label && JSON.stringify(e.label), e.value && `value=${JSON.stringify(e.value)}`, e.id && `id=${e.id}`].filter(Boolean).join(" "));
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
    <div className="space-y-3 text-xs">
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
      {picture && <img src={picture} alt="The screen at this step" className="max-h-[480px] max-w-full rounded-md border border-border" />}
      {(step.logs?.length ?? 0) > 0 && (
        <div>
          <div className="mb-1 font-medium">Log</div>
          <pre className="whitespace-pre-wrap break-words rounded-md border border-border bg-muted/40 p-2 font-mono text-xs">{step.logs?.join("\n")}</pre>
        </div>
      )}
      {tree.length > 0 && (
        <div>
          <div className="mb-1 font-medium">On the screen</div>
          <pre className="whitespace-pre-wrap break-words rounded-md border border-border bg-muted/40 p-2 font-mono text-xs">{tree.join("\n")}</pre>
        </div>
      )}
      {!image && !step.failure && (step.logs?.length ?? 0) === 0 && <div className="text-muted-foreground">Nothing more was kept for this step.</div>}
    </div>
  );
}
