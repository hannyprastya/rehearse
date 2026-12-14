import { useCallback, useEffect, useRef, useState } from "react";
import {
  FileCode2,
  History,
  Layers,
  Moon,
  PanelBottomOpen,
  PanelLeft,
  PanelLeftOpen,
  PanelRightOpen,
  Play,
  RotateCcw,
  Save,
  Smartphone,
  Sparkles,
  Sun,
} from "lucide-react";
import {
  Panel,
  PanelGroup,
  PanelResizeHandle,
  type ImperativePanelHandle,
} from "react-resizable-panels";
import { createStudioClient, type StudioClient } from "./api/client";
import type {
  AiMessage,
  FlowDiagnostic,
  LogEntry,
  SchemaCompletion,
  ScreenView,
  StepStatus,
  StudioInfo,
} from "./api/types";
import { extractSteps, FlowEditor, type ParsedStepLine } from "./components/FlowEditor";
import { HistoryView } from "./components/HistoryView";
import { LiveScreen } from "./components/LiveScreen";
import { Badge } from "./components/ui/badge";
import { Button } from "./components/ui/button";
import { Separator } from "./components/ui/separator";
import { Workbench } from "./components/Workbench";
import { cn } from "./lib/utils";

function appendStepToYaml(flowYaml: string, stepLine: string): string {
  const trimmedStep = stepLine.trim().startsWith("-") ? stepLine.trim() : `- ${stepLine.trim()}`;
  const clean = flowYaml.trimEnd();
  if (/^steps\s*:/m.test(clean)) {
    return `${clean}\n  ${trimmedStep}\n`;
  }
  return `${clean}\nsteps:\n  ${trimmedStep}\n`;
}

export function App() {
  const [dark, setDark] = useState(false);
  const [sidebarOpen, setSidebarOpen] = useState(true);

  const screenPanelRef = useRef<ImperativePanelHandle | null>(null);
  const editorPanelRef = useRef<ImperativePanelHandle | null>(null);
  const workbenchPanelRef = useRef<ImperativePanelHandle | null>(null);
  const [collapsed, setCollapsed] = useState<{ screen: boolean; editor: boolean; workbench: boolean }>({
    screen: false,
    editor: false,
    workbench: false,
  });

  const [client, setClient] = useState<StudioClient | null>(null);
  const [info, setInfo] = useState<StudioInfo | null>(null);
  const [viewMode, setViewMode] = useState<"studio" | "history">("studio");

  const [activeApp, setActiveApp] = useState("till");
  const [screen, setScreen] = useState<ScreenView | null>(null);
  const [schema, setSchema] = useState<SchemaCompletion | null>(null);

  const [flowPath, setFlowPath] = useState("flows/sale-offline.yaml");
  const [flowYaml, setFlowYaml] = useState("");
  const [savedYaml, setSavedYaml] = useState("");
  const [diagnostics, setDiagnostics] = useState<FlowDiagnostic[]>([]);
  const [stepStatuses, setStepStatuses] = useState<Record<number, { status: StepStatus; durationMs: number; error?: string }>>({});

  const [hoveredRef, setHoveredRef] = useState<string | null>(null);
  const [selectedRef, setSelectedRef] = useState<string | null>(null);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [vars, setVars] = useState<Record<string, unknown>>({});

  const [running, setRunning] = useState(false);
  const [aiMessages, setAiMessages] = useState<AiMessage[]>([]);
  const [aiBusy, setAiBusy] = useState(false);
  const [agentRunning, setAgentRunning] = useState(false);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  useEffect(() => {
    let unsub: (() => void) | undefined;
    void (async () => {
      const c = await createStudioClient();
      setClient(c);
      const [inf, sch, fl, lg, vr] = await Promise.all([
        c.getInfo(),
        c.getSchema(),
        c.getFlow(),
        c.getLogs(),
        c.getVars(),
      ]);
      setInfo(inf);
      setSchema(sch);
      setFlowPath(fl.path);
      setFlowYaml(fl.yaml);
      setSavedYaml(fl.yaml);
      setLogs(lg);
      setVars(vr);
      const firstApp = inf.apps[0] ?? "till";
      setActiveApp(firstApp);
      setScreen(await c.getScreen(firstApp));
      unsub = c.subscribeLogs((entry) => setLogs((prev) => [...prev, entry]));
    })();
    return () => unsub?.();
  }, []);

  useEffect(() => {
    if (!client || !flowYaml) return;
    const t = window.setTimeout(() => {
      void client.checkFlow(flowYaml).then(setDiagnostics);
    }, 220);
    return () => window.clearTimeout(t);
  }, [client, flowYaml]);

  const refreshScreenAndVars = useCallback(
    async (appOverride?: string) => {
      if (!client) return;
      const target = appOverride ?? activeApp;
      const [sc, vr] = await Promise.all([client.getScreen(target), client.getVars()]);
      setScreen(sc);
      setVars(vr);
    },
    [client, activeApp]
  );

  async function handleSelectApp(app: string) {
    setActiveApp(app);
    setSelectedRef(null);
    setHoveredRef(null);
    await refreshScreenAndVars(app);
  }

  async function handleSelectFlow(path: string) {
    if (!client) return;
    const fl = await client.getFlow(path);
    setFlowPath(fl.path);
    setFlowYaml(fl.yaml);
    setSavedYaml(fl.yaml);
    setStepStatuses({});
    setViewMode("studio");
  }

  async function handleSave() {
    if (!client) return;
    await client.saveFlow(flowPath, flowYaml);
    setSavedYaml(flowYaml);
  }

  async function handleRestart() {
    if (!client) return;
    setRunning(true);
    try {
      const sc = await client.restart();
      setActiveApp(sc.app);
      setScreen(sc);
      setVars(await client.getVars());
      setStepStatuses({});
      setSelectedRef(null);
    } finally {
      setRunning(false);
    }
  }

  async function handleExecuteAction(yamlLine: string, mode: "run" | "insert") {
    if (mode === "insert") {
      setFlowYaml((prev) => appendStepToYaml(prev, yamlLine));
      return;
    }
    if (!client) return;
    setRunning(true);
    try {
      const { report, screen: nextScreen } = await client.runStep(yamlLine, activeApp);
      setScreen(nextScreen);
      setVars(await client.getVars());
      if (report.status === "passed" || report.status === "warned") {
        setFlowYaml((prev) => {
          const next = appendStepToYaml(prev, yamlLine);
          const count = extractSteps(next).length;
          setStepStatuses((s) => ({ ...s, [count - 1]: { status: report.status, durationMs: report.durationMs } }));
          return next;
        });
      }
    } finally {
      setRunning(false);
    }
  }

  async function handleRunSingle(step: ParsedStepLine) {
    if (!client) return;
    setRunning(true);
    try {
      const { report, screen: nextScreen } = await client.runStep(step.yaml, activeApp);
      setScreen(nextScreen);
      setVars(await client.getVars());
      setStepStatuses((prev) => ({
        ...prev,
        [step.index]: { status: report.status, durationMs: report.durationMs, error: report.failure?.message },
      }));
    } finally {
      setRunning(false);
    }
  }

  async function handleRunSlice(endIndex: number) {
    if (!client) return;
    const steps = extractSteps(flowYaml);
    const limit = Math.min(endIndex, steps.length - 1);
    setRunning(true);
    setStepStatuses({});
    try {
      const fresh = await client.restart();
      setScreen(fresh);
      setActiveApp(fresh.app);
      for (let i = 0; i <= limit; i++) {
        const { report, screen: nextScreen } = await client.runStep(steps[i].yaml, fresh.app);
        setScreen(nextScreen);
        setVars(await client.getVars());
        setStepStatuses((prev) => ({
          ...prev,
          [i]: { status: report.status, durationMs: report.durationMs, error: report.failure?.message },
        }));
        if (report.status === "failed") break;
      }
    } finally {
      setRunning(false);
    }
  }

  async function handleSendChat(prompt: string) {
    if (!client) return;
    const userMsg: AiMessage = {
      id: `u-${Date.now()}`,
      role: "user",
      text: prompt,
      time: new Date().toTimeString().slice(0, 8),
    };
    setAiMessages((prev) => [...prev, userMsg]);
    setAiBusy(true);
    try {
      const reply = await client.aiChat(prompt, flowYaml);
      setAiMessages((prev) => [...prev, reply]);
    } finally {
      setAiBusy(false);
    }
  }

  async function handleStartAgent(goal: string) {
    if (!client) return;
    const userMsg: AiMessage = {
      id: `u-${Date.now()}`,
      role: "user",
      text: `[Agent goal] ${goal}`,
      time: new Date().toTimeString().slice(0, 8),
    };
    setAiMessages((prev) => [...prev, userMsg]);
    setAgentRunning(true);
    try {
      await client.runAgent(goal, (turnMsg, nextScreen, appendedYaml) => {
        setAiMessages((prev) => [...prev, turnMsg]);
        setScreen(nextScreen);
        void client.getVars().then(setVars);
        if (appendedYaml) {
          setFlowYaml((prev) => appendStepToYaml(prev, appendedYaml));
        }
      });
    } finally {
      setAgentRunning(false);
    }
  }

  async function handleStopAgent() {
    if (!client) return;
    await client.stopAgent();
    setAgentRunning(false);
  }

  const dirty = flowYaml !== savedYaml;
  const openCount = Number(!collapsed.screen) + Number(!collapsed.editor) + Number(!collapsed.workbench);

  function collapsePanel(which: "screen" | "editor" | "workbench") {
    if (openCount <= 1) return;
    const ref = which === "screen" ? screenPanelRef : which === "editor" ? editorPanelRef : workbenchPanelRef;
    ref.current?.collapse();
  }

  function expandPanel(which: "screen" | "editor" | "workbench") {
    const ref = which === "screen" ? screenPanelRef : which === "editor" ? editorPanelRef : workbenchPanelRef;
    ref.current?.expand();
  }

  function CollapsedRail({
    label,
    icon,
    side,
    onClick,
  }: {
    label: string;
    icon: React.ReactNode;
    side: "left" | "right";
    onClick: () => void;
  }) {
    return (
      <button
        type="button"
        onClick={onClick}
        title={`Expand ${label}`}
        className="flex h-full w-9 shrink-0 flex-col items-center justify-between rounded-xl border border-border bg-card py-3 text-muted-foreground shadow-xs transition-colors hover:bg-accent hover:text-foreground cursor-pointer"
      >
        <div className="flex flex-col items-center gap-2">
          {side === "left" ? <PanelLeftOpen className="h-3.5 w-3.5" /> : <PanelRightOpen className="h-3.5 w-3.5" />}
          {icon}
        </div>
        <span
          className="text-[11px] font-medium tracking-wide"
          style={{ writingMode: "vertical-rl", transform: "rotate(180deg)" }}
        >
          {label}
        </span>
        <span className="h-2" />
      </button>
    );
  }

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-background text-foreground">
      {/* Collapsible shadcn Sidebar */}
      {sidebarOpen && (
        <aside className="flex w-56 shrink-0 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground">
          <div className="flex h-12 items-center gap-2.5 border-b border-sidebar-border px-3.5">
            <div className="flex h-6 w-6 items-center justify-center rounded-md bg-primary text-primary-foreground text-xs font-bold">
              R
            </div>
            <div className="min-w-0">
              <div className="text-xs font-semibold leading-none">Rehearse Studio</div>
              <div className="mt-0.5 text-[10.5px] text-muted-foreground">Local Offline Stack</div>
            </div>
          </div>

          <div className="flex-1 overflow-y-auto p-2.5 space-y-4">
            <div className="space-y-0.5">
              <div className="px-2 pb-1 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
                Workspace
              </div>
              <button
                onClick={() => setViewMode("studio")}
                className={cn(
                  "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-xs font-medium transition-colors cursor-pointer",
                  viewMode === "studio"
                    ? "bg-sidebar-accent text-sidebar-accent-foreground"
                    : "text-muted-foreground hover:bg-sidebar-accent/60 hover:text-foreground"
                )}
              >
                <Layers className="h-3.5 w-3.5" /> Studio
              </button>
              <button
                onClick={() => setViewMode("history")}
                className={cn(
                  "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-xs font-medium transition-colors cursor-pointer",
                  viewMode === "history"
                    ? "bg-sidebar-accent text-sidebar-accent-foreground"
                    : "text-muted-foreground hover:bg-sidebar-accent/60 hover:text-foreground"
                )}
              >
                <History className="h-3.5 w-3.5" /> Past Runs & Flaky
              </button>
            </div>

            <div className="space-y-0.5">
              <div className="px-2 pb-1 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
                Flows
              </div>
              {info?.flows.map((f) => {
                const active = f === flowPath && viewMode === "studio";
                const short = f.replace(/^flows\//, "");
                return (
                  <button
                    key={f}
                    onClick={() => void handleSelectFlow(f)}
                    className={cn(
                      "flex w-full items-center justify-between gap-2 rounded-md px-2 py-1.5 font-mono text-[11.5px] transition-colors cursor-pointer",
                      active
                        ? "bg-sidebar-accent text-sidebar-accent-foreground font-medium"
                        : "text-muted-foreground hover:bg-sidebar-accent/60 hover:text-foreground"
                    )}
                  >
                    <span className="flex min-w-0 items-center gap-1.5">
                      <FileCode2 className="h-3.5 w-3.5 shrink-0 opacity-70" />
                      <span className="truncate">{short}</span>
                    </span>
                    {active && dirty && <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" />}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Local Session & AI Status Card */}
          <div className="border-t border-sidebar-border p-2.5">
            <div className="rounded-lg border border-border bg-card p-2.5 shadow-xs space-y-1.5">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold">Session</span>
                <Badge variant={info?.mode === "live" ? "success" : "warning"}>
                  {info?.mode === "live" ? "Live" : "Preview"}
                </Badge>
              </div>
              <div className="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                <Sparkles className="h-3 w-3 shrink-0 text-indigo-500" />
                <span className="truncate">
                  {info?.ai.configured ? `${info.ai.provider} · ${info.ai.model}` : "AI unconfigured"}
                </span>
              </div>
            </div>
          </div>
        </aside>
      )}

      {/* Main Content Area */}
      <div className="flex flex-1 min-w-0 flex-col overflow-hidden">
        {/* Top Breadcrumb Header */}
        <header className="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-border bg-card px-3">
          <div className="flex min-w-0 items-center gap-2">
            <Button variant="ghost" size="icon" onClick={() => setSidebarOpen((s) => !s)} title="Toggle sidebar">
              <PanelLeft className="h-4 w-4" />
            </Button>
            <Separator orientation="vertical" className="h-4" />
            <div className="flex min-w-0 items-center gap-1.5 text-xs">
              <span className="text-muted-foreground">
                {viewMode === "studio" ? "Flows" : "Results"}
              </span>
              <span className="text-muted-foreground">/</span>
              <span className="truncate font-mono font-medium">
                {viewMode === "studio" ? flowPath : "rehearse-results"}
              </span>
            </div>
          </div>

          <div className="flex items-center gap-1.5">
            {viewMode === "studio" && (
              <>
                <Button
                  size="sm"
                  disabled={running}
                  onClick={() => void handleRunSlice(extractSteps(flowYaml).length - 1)}
                >
                  <Play className="h-3 w-3" /> Run All
                </Button>
                <Button variant="outline" size="sm" disabled={running} onClick={() => void handleRestart()}>
                  <RotateCcw className="h-3 w-3" /> Restart
                </Button>
                <Button variant="outline" size="sm" disabled={!dirty} onClick={() => void handleSave()}>
                  <Save className="h-3 w-3" /> Save
                </Button>
                <Separator orientation="vertical" className="mx-1 h-4" />
              </>
            )}
            <Button
              variant="ghost"
              size="icon"
              onClick={() => setDark((d) => !d)}
              title={dark ? "Switch to Light Mode" : "Switch to Dark Mode"}
            >
              {dark ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
            </Button>
          </div>
        </header>

        {viewMode === "studio" ? (
          <main className="flex flex-1 min-h-0 flex-col gap-2 p-3">
            <div className="flex flex-1 min-h-0 gap-2">
              {collapsed.screen && (
                <CollapsedRail
                  label="Live Screen"
                  icon={<Smartphone className="h-3.5 w-3.5" />}
                  side="left"
                  onClick={() => expandPanel("screen")}
                />
              )}
              <PanelGroup direction="horizontal" className="h-full flex-1 min-w-0">
                <Panel
                  ref={screenPanelRef}
                  defaultSize={28}
                  minSize={18}
                  collapsible
                  collapsedSize={0}
                  onCollapse={() => setCollapsed((c) => ({ ...c, screen: true }))}
                  onExpand={() => setCollapsed((c) => ({ ...c, screen: false }))}
                >
                  <LiveScreen
                    screen={screen}
                    apps={info?.apps ?? ["till", "system"]}
                    activeApp={activeApp}
                    hoveredRef={hoveredRef}
                    selectedRef={selectedRef}
                    running={running || agentRunning}
                    onSelectApp={(app) => void handleSelectApp(app)}
                    onHoverRef={setHoveredRef}
                    onSelectRef={setSelectedRef}
                    onRefresh={() => void refreshScreenAndVars()}
                    onExecuteStep={(yaml, mode) => void handleExecuteAction(yaml, mode)}
                    onCollapse={openCount > 1 ? () => collapsePanel("screen") : undefined}
                  />
                </Panel>
                <PanelResizeHandle
                  className={cn(
                    "resize-handle",
                    (collapsed.screen || (collapsed.editor && collapsed.workbench)) && "w-0 overflow-hidden"
                  )}
                />
                <Panel
                  ref={editorPanelRef}
                  defaultSize={42}
                  minSize={22}
                  collapsible
                  collapsedSize={0}
                  onCollapse={() => setCollapsed((c) => ({ ...c, editor: true }))}
                  onExpand={() => setCollapsed((c) => ({ ...c, editor: false }))}
                >
                  <FlowEditor
                    value={flowYaml}
                    dark={dark}
                    dirty={dirty}
                    running={running || agentRunning}
                    schema={schema}
                    screen={screen}
                    diagnostics={diagnostics}
                    stepStatuses={stepStatuses}
                    onChange={setFlowYaml}
                    onSave={() => void handleSave()}
                    onRunSingle={(st) => void handleRunSingle(st)}
                    onRunToHere={(idx) => void handleRunSlice(idx)}
                    onCollapse={openCount > 1 ? () => collapsePanel("editor") : undefined}
                  />
                </Panel>
                <PanelResizeHandle
                  className={cn(
                    "resize-handle",
                    (collapsed.workbench || (collapsed.screen && collapsed.editor)) && "w-0 overflow-hidden"
                  )}
                />
                <Panel
                  ref={workbenchPanelRef}
                  defaultSize={30}
                  minSize={18}
                  collapsible
                  collapsedSize={0}
                  onCollapse={() => setCollapsed((c) => ({ ...c, workbench: true }))}
                  onExpand={() => setCollapsed((c) => ({ ...c, workbench: false }))}
                >
                  <Workbench
                    aiInfo={info?.ai ?? { configured: false }}
                    screen={screen}
                    hoveredRef={hoveredRef}
                    selectedRef={selectedRef}
                    logs={logs}
                    vars={vars}
                    aiMessages={aiMessages}
                    aiBusy={aiBusy || running}
                    agentRunning={agentRunning}
                    onHoverRef={setHoveredRef}
                    onSelectRef={setSelectedRef}
                    onSendChat={(p) => void handleSendChat(p)}
                    onStartAgent={(g) => void handleStartAgent(g)}
                    onStopAgent={() => void handleStopAgent()}
                    onExecuteProposed={(yaml, mode) => void handleExecuteAction(yaml, mode)}
                    onCollapse={openCount > 1 ? () => collapsePanel("workbench") : undefined}
                  />
                </Panel>
              </PanelGroup>
              {collapsed.workbench && (
                <CollapsedRail
                  label="Workbench"
                  icon={<Sparkles className="h-3.5 w-3.5" />}
                  side="right"
                  onClick={() => expandPanel("workbench")}
                />
              )}
            </div>

            {collapsed.editor && (
              <button
                type="button"
                onClick={() => expandPanel("editor")}
                title="Expand Flow YAML"
                className="flex h-9 w-full shrink-0 items-center justify-between rounded-xl border border-border bg-card px-3.5 text-xs text-muted-foreground shadow-xs transition-colors hover:bg-accent hover:text-foreground cursor-pointer"
              >
                <span className="flex items-center gap-2 font-medium">
                  <PanelBottomOpen className="h-3.5 w-3.5" />
                  <FileCode2 className="h-3.5 w-3.5" />
                  <span>Flow YAML</span>
                  <span className="font-mono text-[11px] opacity-75">· {flowPath}</span>
                </span>
                <Badge variant="outline">{extractSteps(flowYaml).length} steps</Badge>
              </button>
            )}
          </main>
        ) : (
          client && <HistoryView client={client} onOpenFlow={(p) => void handleSelectFlow(p)} />
        )}
      </div>
    </div>
  );
}
