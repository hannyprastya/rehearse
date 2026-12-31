/**
 * The page with no server behind it, for working on the page itself with
 * `pnpm dev`: an example till, made up here. Never part of the built page.
 */
import type { StudioClient } from "../api/client";
import type { ElementView, FeedEvent, FittingStep, Json, LogLine, ScreenView, Step, StepStatus } from "../api/types";
import { writeStep } from "../flow/yaml";
import { MockStudioSession, SCHEMA_COMPLETION } from "./till";
import type * as Old from "./types";

/** Reads the till's one-line steps: `- tap: { id: pay }`. */
function readStep(line: string): Step {
  const [, verb, rest] = line.match(/^-\s*(\w+):\s*(.*)$/) ?? [];
  if (!rest?.startsWith("{")) return { [verb ?? "see"]: rest ?? "" };
  const args: { [k: string]: Json } = {};
  for (const m of rest.matchAll(/(\w+):\s*("(?:[^"\\]|\\.)*"|[^,}]+)/g)) {
    const v = m[2].trim();
    args[m[1]] = v.startsWith('"') ? (JSON.parse(v) as string) : v;
  }
  return { [verb]: args };
}

function element(e: Old.ElementView): ElementView {
  return {
    ...e,
    selector: { ...e.selector } as { [k: string]: Json },
    steps: e.suggestedSteps.map(
      (s): FittingStep => ({ step: readStep(s.yaml), needs: s.needsInput?.field as FittingStep["needs"] }),
    ),
  };
}

function view(s: Old.ScreenView): ScreenView {
  const elements = s.elements.map(element);
  return { ...s, elements, picture: s.screenshotUrl, seen: JSON.stringify([s.app, s.screenshotUrl]) };
}

export function demoClient(): StudioClient {
  const till = new MockStudioSession();
  const versions = new Map<string, number>();
  const version = (path: string) => String(versions.get(path) ?? 0);
  let on = true;
  let environment = "dev";
  let tell: (e: FeedEvent) => void = () => {};
  let id = 0;
  const line = (l: Old.LogEntry): LogLine => ({
    type: "log",
    id: ++id,
    time: Date.now(),
    level: l.level,
    app: l.app ?? null,
    message: l.message,
  });
  return {
    demo: true,
    info: async () => {
      const i = till.getInfo();
      return {
        version: "demo",
        flows: i.flows,
        shared: [],
        running: false,
        environments: { all: ["dev", "stg"].map((name) => ({ name, agents: true, file: null })), chosen: environment },
        plans: [{ name: "smoke", flows: i.flows.slice(0, 1), environment: null, problem: null }],
        session: on ? { state: "running", flow: i.activeFlow, apps: ["till"], platform: "android", environment, agents: true } : { state: "none" },
        ai: { provider: "demo", model: "made-up answers", problem: null, busy: false },
      };
    },
    words: async () => ({
      verbs: SCHEMA_COMPLETION.verbs,
      selectorKeys: SCHEMA_COMPLETION.selectorKeys.map((k) => k.name),
      modifiers: ["on", "timeout", "settle", "when", "label", "optional", "say", "show"],
    }),
    screen: async (app, seen) => {
      const s = view(till.getScreen(app));
      return s.seen === seen ? null : s;
    },
    vars: async () => till.getVars() as Record<string, Json>,
    readFlow: async (path) => ({ ...till.getFlow(path), version: version(path) }),
    saveFlow: async (path, yaml) => {
      till.saveFlow(path, yaml);
      versions.set(path, Number(version(path)) + 1);
      return version(path);
    },
    renameFlow: async () => {},
    deleteFlow: async () => {},
    readStep: async (yaml) => readStep(`- ${yaml}`),
    keepSecret: async () => {},
    runFlows: async () => {},
    runPlan: async () => {},
    stopFlows: async () => {},
    checkFlow: async (yaml) => ({
      problems: till.checkFlow(yaml).map((d) => ({ line: d.line, step: null, message: d.message })),
      leftOut: null,
    }),
    workspace: async () => ({
      files: ["rehearse.yaml"],
      path: "rehearse.yaml",
      yaml: "name: demo\nflows: [flows/*.yaml]\n",
      version: "0",
      settings: ["name", "flows", "apps", "env", "secrets", "ai"].map((name) => ({ name, detail: null })),
    }),
    saveWorkspace: async () => "0",
    checkWorkspace: async () => [],
    checkAll: async () => [],
    runAgain: async () => {},
    chooseEnvironment: async (name) => {
      environment = name;
    },
    startSession: async () => {
      await till.restart();
      on = true;
      tell({ type: "session" });
    },
    stopSession: async () => {
      on = false;
      tell({ type: "session" });
    },
    step: async (step) => {
      const text = typeof step === "string" ? step : writeStep(step);
      const { report } = await till.runStep(text);
      return { ...report, written: typeof step === "string" ? null : step };
    },
    stopStep: async () => {},
    follow(onEvent) {
      tell = onEvent;
      for (const l of till.getLogs()) onEvent(line(l));
      return till.onLog((l) => onEvent(line(l)));
    },
    runs: async () =>
      till.getPastRuns().map((r) => ({ ...r, seed: String(r.seed), files: ["flows/sale-offline.yaml"], session: false })),
    run: async (run) => {
      const d = till.getPastRunDetail(run);
      const steps = (s: Old.PastStepDoc) => ({ ...s, screenshot: s.screenshotUrl });
      return { ...d, flows: d.flows.map((f) => ({ ...f, steps: f.steps.map(steps) })) };
    },
    runFile: async (_, path) => (await fetch(path)).blob(),
    show: async () => {},
    guides: async () => ({ guides: [], drawing: null }),
    lookAt: async () => {
      throw new Error("The demo has no guides.");
    },
    drawGuide: async () => {},
    stopDrawing: async () => {},
    reportPdf: async () => "report.pdf",
    devices: async () => ({ attached: ["android: emulator-5554"], emulators: ["Pixel_8"], problem: null, left: [] }),
    startDevice: async () => "emulator-5556",
    restoreDevices: async () => [],
    flaky: async () =>
      till.getFlakySteps().map((f) => ({
        file: f.flowFile,
        flow: f.flowName,
        platform: "android",
        step: [3],
        text: f.stepText,
        passed: f.passCount,
        failed: f.failCount,
        failure: f.lastError ?? null,
        results: f.recentStatuses.map((s) => s === "passed"),
      })),
    chat: async (asked) => {
      const m = await till.aiChat(asked);
      const steps = (m.proposedSteps ?? []).map((p) => ({ why: p.reason, written: readStep(p.yaml), runs: true }));
      return { text: m.text, steps };
    },
    startAgent: async (goal) => {
      void till
        .runAgent(goal, (m, _screen, added) => {
          if (!m.agentStep) return;
          const { turn, yaml, status } = m.agentStep;
          const written = added ? readStep(added) : null;
          tell({ type: "agent", turn, text: yaml, why: m.text, status: status as StepStatus, written });
        })
        .then(() => tell({ type: "agent", end: "done", text: "That was the demo's plan." }));
    },
    stopAgent: async () => till.stopAgent(),
  };
}
