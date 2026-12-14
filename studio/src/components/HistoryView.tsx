import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Clock,
  ExternalLink,
  Timer,
  XCircle,
} from "lucide-react";
import type { StudioClient } from "../api/client";
import type { FlakyStepSummary, PastRunDetail, PastRunSummary, PastStepDoc } from "../api/types";
import { cn } from "../lib/utils";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "./ui/card";

interface Props {
  client: StudioClient;
  onOpenFlow: (flowPath: string) => void;
}

export function HistoryView({ client, onOpenFlow }: Props) {
  const [runs, setRuns] = useState<PastRunSummary[]>([]);
  const [selectedRunId, setSelectedRunId] = useState<string | null>(null);
  const [detail, setDetail] = useState<PastRunDetail | null>(null);
  const [selectedStep, setSelectedStep] = useState<PastStepDoc | null>(null);
  const [flaky, setFlaky] = useState<FlakyStepSummary[]>([]);

  useEffect(() => {
    void (async () => {
      const [r, f] = await Promise.all([client.getPastRuns(), client.getFlakySteps()]);
      setRuns(r);
      setFlaky(f);
      if (r.length > 0) setSelectedRunId(r[0].run);
    })();
  }, [client]);

  useEffect(() => {
    if (!selectedRunId) return;
    void (async () => {
      const d = await client.getPastRunDetail(selectedRunId);
      setDetail(d);
      const firstFailed = d.flows.flatMap((fl) => fl.steps).find((s) => s.status === "failed");
      setSelectedStep(firstFailed ?? d.flows[0]?.steps[0] ?? null);
    })();
  }, [client, selectedRunId]);

  const totalFlows = runs.reduce((acc, r) => acc + r.passed + r.failed, 0);
  const totalPassed = runs.reduce((acc, r) => acc + r.passed, 0);
  const passRate = totalFlows > 0 ? Math.round((totalPassed / totalFlows) * 100) : 100;
  const avgSec = runs.length > 0 ? (runs.reduce((a, r) => a + r.durationMs, 0) / runs.length / 1000).toFixed(1) : "0.0";

  return (
    <div className="flex flex-1 min-h-0 flex-col gap-3 overflow-hidden p-3">
      {/* KPI Stat Row (shadcn dashboard style) */}
      <div className="grid shrink-0 grid-cols-2 gap-3 lg:grid-cols-4">
        <Card>
          <CardContent className="flex items-center justify-between p-3.5">
            <div>
              <div className="text-[11px] font-medium text-muted-foreground">Recorded Runs</div>
              <div className="mt-1 text-xl font-bold tracking-tight">{runs.length}</div>
            </div>
            <div className="rounded-lg bg-muted p-2 text-muted-foreground">
              <Clock className="h-4 w-4" />
            </div>
          </CardContent>
        </Card>
        <Card>
          <CardContent className="flex items-center justify-between p-3.5">
            <div>
              <div className="text-[11px] font-medium text-muted-foreground">Pass Rate</div>
              <div className="mt-1 text-xl font-bold tracking-tight">{passRate}%</div>
            </div>
            <div className="rounded-lg bg-emerald-500/10 p-2 text-emerald-600 dark:text-emerald-400">
              <Activity className="h-4 w-4" />
            </div>
          </CardContent>
        </Card>
        <Card>
          <CardContent className="flex items-center justify-between p-3.5">
            <div>
              <div className="text-[11px] font-medium text-muted-foreground">Avg Duration</div>
              <div className="mt-1 text-xl font-bold tracking-tight">{avgSec}s</div>
            </div>
            <div className="rounded-lg bg-muted p-2 text-muted-foreground">
              <Timer className="h-4 w-4" />
            </div>
          </CardContent>
        </Card>
        <Card>
          <CardContent className="flex items-center justify-between p-3.5">
            <div>
              <div className="text-[11px] font-medium text-muted-foreground">Flaky Steps</div>
              <div className="mt-1 text-xl font-bold tracking-tight">{flaky.length}</div>
            </div>
            <div className="rounded-lg bg-amber-500/10 p-2 text-amber-600 dark:text-amber-400">
              <AlertTriangle className="h-4 w-4" />
            </div>
          </CardContent>
        </Card>
      </div>

      {/* Main 3-Column History Dashboard */}
      <div className="grid flex-1 min-h-0 grid-cols-1 gap-3 lg:grid-cols-[290px_1fr_320px]">
        {/* Runs & Flaky List */}
        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>Past Runs</CardTitle>
            <span className="font-mono text-[10.5px] text-muted-foreground">rehearse-results/</span>
          </CardHeader>
          <div className="flex-1 min-h-0 space-y-2 overflow-y-auto p-3">
            {runs.map((r) => (
              <div
                key={r.run}
                onClick={() => setSelectedRunId(r.run)}
                className={cn(
                  "cursor-pointer rounded-lg border border-border p-2.5 transition-colors hover:bg-accent/60",
                  r.run === selectedRunId && "border-foreground/30 bg-accent"
                )}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-mono text-[11.5px] font-semibold">{r.run}</span>
                  <Badge variant={r.failed === 0 ? "success" : "destructive"}>
                    {r.passed} ok · {r.failed} fail
                  </Badge>
                </div>
                <div className="mt-1.5 flex items-center justify-between text-[11px] text-muted-foreground">
                  <span>{r.platform}</span>
                  <span>
                    {(r.durationMs / 1000).toFixed(1)}s · seed {r.seed}
                  </span>
                </div>
              </div>
            ))}

            <div className="pt-3 pb-1 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
              Flaky Steps
            </div>
            {flaky.map((f, i) => (
              <div key={i} className="rounded-lg border border-border bg-muted/25 p-2.5">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold truncate">{f.flowName}</span>
                  <Badge variant="warning">{f.flakinessPct}% flaky</Badge>
                </div>
                <div className="mt-1 font-mono text-[11px] text-foreground">{f.stepText}</div>
                <div className="mt-2 flex gap-1">
                  {f.recentStatuses.map((st, idx) => (
                    <span
                      key={idx}
                      title={st}
                      className={cn("h-2.5 w-2.5 rounded-[3px]", st === "passed" ? "bg-emerald-500" : "bg-rose-500")}
                    />
                  ))}
                </div>
                {f.lastError && (
                  <div className="mt-1.5 text-[11px] text-rose-600 dark:text-rose-400">{f.lastError}</div>
                )}
                <div className="mt-2">
                  <Button variant="outline" size="xs" onClick={() => onOpenFlow(f.flowFile)}>
                    <ExternalLink className="h-3 w-3" /> Open in Studio
                  </Button>
                </div>
              </div>
            ))}
          </div>
        </Card>

        {/* Run Timeline */}
        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>Run Details {detail ? `· ${detail.run}` : ""}</CardTitle>
            {detail && (
              <Badge variant="outline">
                Rehearse {detail.rehearse} · {detail.platform}
              </Badge>
            )}
          </CardHeader>
          <div className="flex-1 min-h-0 space-y-5 overflow-y-auto p-3.5">
            {detail?.flows.map((fl) => (
              <div key={fl.index} className="space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    {fl.status === "passed" ? (
                      <CheckCircle2 className="h-4 w-4 text-emerald-500" />
                    ) : (
                      <XCircle className="h-4 w-4 text-rose-500" />
                    )}
                    <span className="font-semibold">{fl.name}</span>
                    <span className="font-mono text-[11px] text-muted-foreground">{fl.file}</span>
                  </div>
                  <Button variant="outline" size="xs" onClick={() => onOpenFlow(fl.file)}>
                    Open in Studio
                  </Button>
                </div>

                <div className="divide-y divide-border overflow-hidden rounded-lg border border-border">
                  {fl.steps.map((st) => {
                    const isSel = selectedStep === st;
                    return (
                      <div
                        key={st.step.join(".")}
                        onClick={() => setSelectedStep(st)}
                        className={cn(
                          "cursor-pointer px-3 py-2 transition-colors hover:bg-accent/60",
                          isSel && "bg-accent"
                        )}
                      >
                        <div className="flex items-center justify-between gap-2 font-mono text-xs">
                          <div className="flex min-w-0 items-center gap-2">
                            <span
                              className={cn(
                                "h-2 w-2 shrink-0 rounded-full",
                                st.status === "passed" ? "bg-emerald-500" : "bg-rose-500"
                              )}
                            />
                            <span className="truncate">
                              {st.step.join(".")}. {st.text}
                            </span>
                          </div>
                          <span className="shrink-0 text-[11px] text-muted-foreground">{st.durationMs}ms</span>
                        </div>
                        {st.failure && (
                          <div className="mt-1.5 rounded-md border border-rose-500/25 bg-rose-500/10 p-2 text-[11px] text-rose-700 dark:text-rose-300">
                            <strong>{st.failure.code}:</strong> {st.failure.message}
                            {st.failure.nearest?.map((n, idx) => (
                              <div key={idx} className="mt-1 font-mono text-amber-700 dark:text-amber-400">
                                nearest: {n}
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </div>
            ))}
          </div>
        </Card>

        {/* Step Screenshot & Tree Artifact */}
        <Card className="flex flex-col overflow-hidden">
          <CardHeader>
            <CardTitle>Step Artifact & Tree</CardTitle>
          </CardHeader>
          <div className="flex-1 min-h-0 space-y-3 overflow-y-auto p-3.5">
            {selectedStep ? (
              <>
                {selectedStep.screenshotUrl && (
                  <div className="flex justify-center rounded-lg border border-border bg-muted/40 p-3">
                    <img
                      src={selectedStep.screenshotUrl}
                      alt="Step screenshot"
                      className="w-48 rounded-xl border-2 border-zinc-900 shadow-md"
                    />
                  </div>
                )}
                {selectedStep.treeLines && selectedStep.treeLines.length > 0 && (
                  <div className="space-y-1">
                    <div className="text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
                      Tree Snapshot
                    </div>
                    <pre className="m-0 overflow-x-auto rounded-lg border border-border bg-muted/40 p-2.5 font-mono text-[11px] whitespace-pre-wrap">
                      {selectedStep.treeLines.join("\n")}
                    </pre>
                  </div>
                )}
                {selectedStep.logs.length > 0 && (
                  <div className="space-y-1">
                    <div className="text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
                      Step Logs
                    </div>
                    <pre className="m-0 overflow-x-auto rounded-lg border border-border bg-muted/40 p-2.5 font-mono text-[11px] whitespace-pre-wrap">
                      {selectedStep.logs.join("\n")}
                    </pre>
                  </div>
                )}
              </>
            ) : (
              <div className="text-xs text-muted-foreground">Select a step to inspect its screenshot and tree.</div>
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}
