import { useEffect, useRef, useState, type ReactNode } from "react";
import { setNonce as setStyleNonce } from "get-nonce";
import {
  Clapperboard,
  Ellipsis,
  FileCode2,
  History,
  Moon,
  PanelBottomOpen,
  PanelLeft,
  PanelLeftOpen,
  PanelRightOpen,
  Play,
  Plus,
  Power,
  RotateCcw,
  Save,
  Settings,
  Smartphone,
  Square,
  Sun,
  Wrench,
} from "lucide-react";
import { Toaster } from "sonner";
import {
  Panel,
  PanelGroup,
  PanelResizeHandle,
  setNonce,
  type ImperativePanelHandle,
} from "react-resizable-panels";
import { connect, type StudioClient } from "./api/client";
import { DeleteFlow, FilePath, LeaveUnsaved, NewEnvironment, NewFlow, SwitchWhileRunning } from "./components/Dialogs";
import { FlowEditor } from "./components/FlowEditor";
import { FlowMenu } from "./components/FlowMenu";
import { FlowTree, ProblemMark } from "./components/FlowTree";
import { GuidesSidebar, GuidesView } from "./components/GuidesView";
import { HistoryView, RunsSidebar, useRuns } from "./components/HistoryView";
import { LiveScreen } from "./components/LiveScreen";
import { RunControls } from "./components/RunFlows";
import { Spinner, useElapsed } from "./components/ui/activity";
import { Badge } from "./components/ui/badge";
import { Button } from "./components/ui/button";
import { Glide } from "./components/ui/glide";
import { Logo } from "./components/ui/logo";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "./components/ui/dropdown-menu";
import { Input } from "./components/ui/input";
import { Select, SelectContent, SelectItem, SelectSeparator, SelectTrigger, SelectValue } from "./components/ui/select";
import { Separator } from "./components/ui/separator";
import { SettingsView } from "./components/SettingsView";
import { Workbench } from "./components/Workbench";
import { NONCE } from "./lib/nonce";
import { uncover } from "./lib/theme";
import { useAim, useBriefly } from "./lib/useAim";
import { cn } from "./lib/utils";
import { useGuides } from "./useGuides";
import { useStudio } from "./useStudio";
import { useWorkspace } from "./useWorkspace";

if (NONCE) {
  setNonce(NONCE);
  // The styles Radix's menus and dialogs add, which the page's policy lets in only with it.
  setStyleNonce(NONCE);
}

/** The page, once there is a server to ask; until then, why there is none. */
export function App() {
  const [client, setClient] = useState<StudioClient | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    connect().then(setClient, (e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  }, []);
  if (client) return <Desk client={client} />;
  return (
    <div className="flex h-full items-center justify-center p-6 text-center text-sm">
      {problem ? (
        <div className="max-w-md space-y-2">
          <div className="font-semibold">Studio can't be opened from here</div>
          <div className="text-muted-foreground">{problem}</div>
          <div className="text-muted-foreground">
            Run <code className="font-mono">rehearse studio</code> and use the link it prints.
          </div>
        </div>
      ) : (
        <div className="flex items-center gap-2 text-muted-foreground">
          <Logo state="busy" />
          <span>Opening Studio…</span>
        </div>
      )}
    </div>
  );
}

/** The menu's own last entry: no environment can have this name. */
const ADD = "+";

type Pane = "screen" | "editor" | "workbench";
type View = "studio" | "runs" | "guides" | "settings";
const TITLES: Record<View, string> = { studio: "Flows", runs: "Runs", guides: "Guides", settings: "Settings" };

function Desk({ client }: { client: StudioClient }) {
  const studio = useStudio(client);
  const { session, path } = studio;
  const [dark, setDark] = useState(() => window.matchMedia("(prefers-color-scheme: dark)").matches);
  const [sidebar, setSidebar] = useState(true);
  const [view, setView] = useState<View>("studio");
  const workspace = useWorkspace(client, studio.refreshInfo);
  const history = useRuns(client, view === "runs", studio.batch?.run);
  const guides = useGuides(client, view === "guides", studio.drawing, studio.noteDrawing, [
    ...(studio.dirty && path !== null ? [path] : []),
    ...workspace.dirtyFiles,
  ]);
  const drawing = studio.drawing?.running ? studio.drawing.guide : null;
  const [hovered, setHovered] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [recording, setRecording] = useState(false);
  const [find, setFind] = useState("");
  /** What is being done to the open file itself. */
  const [filing, setFiling] = useState<"rename" | "copy" | "delete" | null>(null);
  const [addingEnvironment, setAddingEnvironment] = useState(false);
  /** The environment to switch to, once the person agrees to stop what runs. */
  const [switching, setSwitching] = useState<string | null>(null);
  /** What to do once the person agrees to lose what is not saved. */
  const [leaving, setLeaving] = useState<(() => void) | null>(null);

  const panes = {
    screen: useRef<ImperativePanelHandle | null>(null),
    editor: useRef<ImperativePanelHandle | null>(null),
    workbench: useRef<ImperativePanelHandle | null>(null),
  };
  const [collapsed, setCollapsed] = useState<Record<Pane, boolean>>({ screen: false, editor: false, workbench: false });
  const open = Object.values(collapsed).filter((c) => !c).length;
  const collapse = (p: Pane) => (open > 1 ? () => panes[p].current?.collapse() : undefined);
  const expand = (p: Pane) => panes[p].current?.expand();
  const pane = (p: Pane) => ({
    ref: panes[p],
    collapsible: true,
    collapsedSize: 0,
    onCollapse: () => setCollapsed((c) => ({ ...c, [p]: true })),
    onExpand: () => setCollapsed((c) => ({ ...c, [p]: false })),
  });

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);

  // Saved wherever the cursor is, not only in the editor.
  const save = useRef(studio.save);
  save.current = view === "settings" ? (workspace.canSave ? workspace.save : () => {}) : view === "guides" ? guides.save : studio.save;
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "s" && !e.defaultPrevented) {
        e.preventDefault();
        save.current();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  function leave(then: () => void) {
    if (studio.dirty) setLeaving(() => then);
    else then();
  }
  const openFlow = (p: string, line?: number) =>
    leave(() => {
      void studio.open(p, line);
      setView("studio");
    });
  /** The first thing Check all found wrong with a file, when it found anything. */
  const problemOf = (f: string) => studio.found?.find((x) => x.path === f);
  const planProblem = (name: string) => studio.found?.find((x) => x.plan === name)?.message;

  const { all: environments, chosen } = studio.environments;
  function pickEnvironment(name: string) {
    if (studio.busy && session.state === "running") setSwitching(name);
    else studio.switchTo(name);
  }

  const flows = studio.info?.flows ?? [];
  const { shared } = studio;
  const taken = [...flows, ...shared];
  // One not saved yet is in no list of the server's.
  const fresh = path !== null && !taken.includes(path) ? [path] : [];
  const listed = studio.isShared ? flows : [...flows, ...fresh];
  const sharedListed = studio.isShared ? [...shared, ...fresh] : shared;
  const entry = (f: string, label: string, depth: number) => (
    <Entry
      key={f}
      on={f === path && view === "studio"}
      disabled={studio.busy}
      depth={depth}
      onClick={() => {
        const line = problemOf(f)?.line ?? undefined;
        if (f !== path) return openFlow(f, line);
        setView("studio");
        if (line !== undefined) studio.goToLine(line);
      }}
    >
      <FileCode2 className="h-3.5 w-3.5 shrink-0 opacity-70" />
      <span className="truncate font-mono text-[0.8125rem]" title={f}>
        {label}
      </span>
      {f === path && studio.dirty && <span title="Not saved" className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" />}
      {problemOf(f) && <ProblemMark why={problemOf(f)?.message ?? ""} />}
    </Entry>
  );
  const other = session.state === "running" && path !== null && session.flow !== path ? session.flow : null;

  // One clear status for the header pill and top progress line, regardless of which tab is open.
  const runningStepIndex = Object.entries(studio.results).find(([, r]) => r.status === "running")?.[0];
  const batchDone = studio.batch?.flows.filter((f) => f.status).length ?? 0;
  const activity: { key: string; label: string; target?: View } | null = studio.stoppingBatch
    ? { key: "stopping-batch", label: "Stopping flows", target: view !== "runs" ? "runs" : undefined }
    : studio.batch?.running
      ? {
          key: `batch:${studio.batch.plan ?? "flows"}`,
          label: `Running ${studio.batch.plan ? studio.batch.plan : "flows"}${
            studio.batch.total ? ` (${batchDone}/${studio.batch.total})` : batchDone > 0 ? ` (${batchDone} done)` : ""
          }`,
          target: view !== "runs" ? "runs" : undefined,
        }
      : studio.stoppingSession
        ? { key: "stopping-session", label: "Stopping app" }
        : studio.stoppingRun
          ? { key: "stopping-run", label: "Stopping run", target: view !== "studio" ? "studio" : undefined }
          : studio.stoppingAgent
            ? { key: "stopping-agent", label: "Stopping agent", target: view !== "studio" ? "studio" : undefined }
            : studio.starting
              ? { key: "starting", label: "Starting app", target: view !== "studio" ? "studio" : undefined }
              : studio.agentBusy
                ? { key: "agent", label: "Agent working", target: view !== "studio" ? "studio" : undefined }
                : studio.runInProgress
                  ? {
                      key: "run",
                      label:
                        runningStepIndex !== undefined
                          ? `Step ${Number(runningStepIndex) + 1}/${studio.steps.length}`
                          : "Running step",
                      target: view !== "studio" ? "studio" : undefined,
                    }
                  : studio.thinking
                    ? { key: "thinking", label: "AI thinking", target: view !== "studio" ? "studio" : undefined }
                    : drawing !== null
                      ? { key: "drawing", label: "Drawing a video", target: view !== "guides" ? "guides" : undefined }
                      : null;
  const elapsed = useElapsed(activity !== null, activity?.key);
  const aim = useAim(studio);

  // How a run ended, said for a moment by the line under the header and the mark.
  const { batch, lastRun, runTotal } = studio;
  const flowRan = useBriefly(lastRun?.status === "stopped" ? null : lastRun, 1800);
  const flowsRan = useBriefly(batch && !batch.running && batch.run ? batch : null, 1800);
  const passed = flowRan ? flowRan.status === "passed" : flowsRan?.flows.every((f) => f.status === "passed");
  const end = activity || passed === undefined ? undefined : passed ? "passed" : "failed";
  const stepsDone = Object.values(studio.results).filter((r) => r.status !== "running" && r.status !== "failed").length;
  const done = batch?.running
    ? batch.total
      ? batchDone / batch.total
      : null
    : runTotal && !studio.starting && !studio.stoppingRun
      ? stepsDone / runTotal
      : null;
  /** How far the last run got, for the line to stay there as it goes. */
  const reached = useRef(0);
  if (done !== null) reached.current = done;
  else if (activity) reached.current = 0;
  else if (end === "passed") reached.current = 1;
  const studioActive = studio.runInProgress || studio.starting || studio.agentBusy;

  return (
    <div className="flex h-full w-full overflow-hidden bg-background text-foreground">
      {/* Folded away, not taken out, so that it can slide. */}
      <aside
        inert={!sidebar}
        className={cn(
          "shrink-0 overflow-hidden bg-sidebar text-sidebar-foreground transition-[width] duration-300 ease-(--ease-out)",
          !sidebar ? "w-0" : view === "runs" ? "w-64" : "w-56",
        )}
      >
        <div className={cn("flex h-full flex-col border-r border-sidebar-border", view === "runs" ? "w-64" : "w-56")}>
          <div className="flex h-12 shrink-0 items-center gap-2.5 border-b border-sidebar-border px-3.5 text-sm font-semibold">
            <Logo state={activity ? "busy" : (end ?? "still")} />
            Rehearse Studio
          </div>
          <div className="min-h-0 flex-1 space-y-4 overflow-y-auto p-2.5">
            <div className="relative space-y-0.5">
              <Glide to="[data-on=true]" className="rounded-md bg-sidebar-accent" />
              <Entry on={view === "studio"} onClick={() => setView("studio")}>
                <Wrench className="h-3.5 w-3.5" /> Flows
                {studioActive && view !== "studio" && <Spinner className="ml-auto h-3 w-3 text-indigo-500" />}
              </Entry>
              <Entry on={view === "runs"} onClick={() => setView("runs")}>
                <History className="h-3.5 w-3.5" /> Runs
                {studio.batch?.running && <Spinner className="ml-auto h-3 w-3 text-indigo-500" />}
              </Entry>
              <Entry on={view === "guides"} onClick={() => setView("guides")}>
                <Clapperboard className="h-3.5 w-3.5" /> Guides
                {drawing !== null ? (
                  <Spinner className="ml-auto h-3 w-3 text-indigo-500" />
                ) : (
                  guides.dirty && <span title="Not saved" className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" />
                )}
              </Entry>
              <Entry on={view === "settings"} onClick={() => setView("settings")}>
                <Settings className="h-3.5 w-3.5" /> Settings
                {workspace.dirty && <span title="Not saved" className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-amber-500" />}
              </Entry>
            </div>
            {view === "runs" ? (
              <RunsSidebar history={history} flows={flows} onOpenFlow={openFlow} />
            ) : view === "guides" ? (
              <GuidesSidebar guides={guides} drawing={drawing} />
            ) : (
              <>
                <div className="space-y-0.5">
                  <div className="flex items-center justify-between pl-2 text-xs font-medium text-muted-foreground">
                    Flows
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      title="New flow"
                      disabled={path === null || studio.busy}
                      onClick={() => leave(() => setCreating(true))}
                    >
                      <Plus className="h-3.5 w-3.5" />
                    </Button>
                  </div>
                  {studio.info && listed.length === 0 && (
                    <div className="px-2 py-1 text-xs text-muted-foreground">
                      No flows in this workspace. Add one with a `name:`, an `app:` and a step, then load this page again.
                    </div>
                  )}
                  {taken.length > 6 && (
                    <Input value={find} onChange={(e) => setFind(e.target.value)} placeholder="Find a flow" className="mb-1 h-7 text-xs" />
                  )}
                  <div className="relative">
                    <Glide to="[data-on=true]" className="rounded-md bg-sidebar-accent" />
                    <FlowTree paths={listed} plans={studio.plans} find={find} entry={entry} planProblem={planProblem} />
                  </div>
                </div>
                {sharedListed.length > 0 && (
                  <div className="space-y-0.5">
                    <div className="pl-2 text-xs font-medium text-muted-foreground" title="Steps that flows call with a `flow:` step">
                      Shared steps
                    </div>
                    <div className="relative">
                      <Glide to="[data-on=true]" className="rounded-md bg-sidebar-accent" />
                      <FlowTree paths={sharedListed} plans={[]} find={find} entry={entry} />
                    </div>
                  </div>
                )}
              </>
            )}
          </div>
          <div className="flex shrink-0 items-center justify-between gap-2 border-t border-sidebar-border px-3.5 py-2.5 text-xs">
            <span
              className="flex min-w-0 items-center gap-2 truncate text-muted-foreground"
              title={"flow" in session ? session.flow : undefined}
            >
              {studio.stoppingSession ? (
                <>
                  <Spinner className="h-3 w-3 text-indigo-500" />
                  <span className="truncate text-foreground">Stopping app…</span>
                </>
              ) : studio.starting ? (
                <>
                  <Spinner className="h-3 w-3 text-indigo-500" />
                  <span className="truncate text-foreground">Starting app…</span>
                </>
              ) : session.state === "running" ? (
                <>
                  <span className="h-2 w-2 shrink-0 rounded-full bg-emerald-500" />
                  <span className="truncate">
                    Running on {session.environment ? `${session.environment}, ` : ""}
                    {session.platform}
                  </span>
                </>
              ) : (
                <>
                  <span className="h-2 w-2 shrink-0 rounded-full bg-muted-foreground/40" />
                  <span className="truncate">App not running</span>
                </>
              )}
            </span>
            {client.demo ? (
              <Badge variant="warning">Demo, not real</Badge>
            ) : (
              session.state === "running" && (
                <Button variant="ghost" size="icon" className="h-6 w-6" title="Stop the app, and put the device back" disabled={studio.busy} onClick={studio.stopSession}>
                  {studio.stoppingSession ? <Spinner className="h-3.5 w-3.5" /> : <Power className="h-3.5 w-3.5" />}
                </Button>
              )
            )}
          </div>
        </div>
      </aside>

      <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <header className="relative flex h-12 shrink-0 items-center justify-between gap-3 border-b border-border bg-card px-3">
          <div className="flex min-w-0 items-center gap-2">
            <Button variant="ghost" size="icon" onClick={() => setSidebar((s) => !s)} title="Show or hide the sidebar">
              <PanelLeft className="h-4 w-4" />
            </Button>
            <Separator orientation="vertical" className="h-4" />
            <span className="truncate font-mono text-sm font-medium">
              {view === "studio" ? (path ?? "No flow open") : TITLES[view]}
            </span>
            {view === "runs" && history.passRate !== null && (
              <span
                className="hidden truncate text-xs text-muted-foreground sm:inline"
                title={`${history.tests.length} run${history.tests.length === 1 ? "" : "s"}: ${history.passed} of ${history.all} flows passed (${history.passRate}%).`}
              >
                {history.tests.length} run{history.tests.length === 1 ? "" : "s"} · {history.passRate}% passed
              </span>
            )}
            {view === "studio" && path !== null && (
              <DropdownMenu>
                <DropdownMenuTrigger asChild disabled={studio.busy}>
                  <Button variant="ghost" size="icon" aria-label="This file" title="Rename, duplicate or delete this file">
                    <Ellipsis className="h-4 w-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  {!studio.dirty && <DropdownMenuItem onSelect={() => setFiling("rename")}>Rename…</DropdownMenuItem>}
                  <DropdownMenuItem onSelect={() => setFiling("copy")}>Duplicate…</DropdownMenuItem>
                  {!studio.dirty && (
                    <DropdownMenuItem className="text-rose-600 dark:text-rose-400" onSelect={() => setFiling("delete")}>
                      Delete…
                    </DropdownMenuItem>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
            {activity && (
              <button
                type="button"
                disabled={!activity.target}
                onClick={() => activity.target && setView(activity.target)}
                title={activity.target ? `Jump to ${TITLES[activity.target]}` : activity.label}
                className={cn(
                  "enter-pop flex items-center gap-1.5 rounded-full border border-indigo-500/30 bg-indigo-500/10 px-2.5 py-1 text-xs font-medium text-indigo-700 dark:text-indigo-300",
                  activity.target ? "cursor-pointer hover:bg-indigo-500/20" : "cursor-default",
                )}
              >
                <Spinner className="h-3 w-3 text-indigo-500" />
                <span className="max-w-44 truncate">{activity.label}</span>
                <span className="font-mono text-[0.6875rem] tabular-nums opacity-75">{elapsed}</span>
              </button>
            )}
            {environments.length > 0 && (
              <Select
                value={chosen ?? ""}
                disabled={session.state === "starting"}
                onValueChange={(v) => {
                  if (v === ADD) setAddingEnvironment(true);
                  else pickEnvironment(v);
                }}
              >
                <SelectTrigger
                  aria-label="Environment"
                  title="Where the app runs: switching starts it again there"
                  className={cn(
                    "h-7 w-auto min-w-24 font-medium",
                    chosen === null && "border-amber-500 text-amber-700 dark:text-amber-300",
                  )}
                >
                  <SelectValue placeholder="Choose environment" />
                </SelectTrigger>
                <SelectContent align="end">
                  {environments.map((e) => (
                    <SelectItem key={e.name} value={e.name}>
                      {e.name}
                    </SelectItem>
                  ))}
                  <SelectSeparator />
                  <SelectItem value={ADD}>Add environment…</SelectItem>
                </SelectContent>
              </Select>
            )}
            {view === "studio" && (
              <>
                {studio.runInProgress ? (
                  <Button
                    key="stop"
                    size="sm"
                    variant="destructive"
                    disabled={studio.stoppingRun}
                    onClick={studio.stopRun}
                    title="Stop the running flow"
                  >
                    {studio.stoppingRun ? (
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
                  <Button
                    key="run"
                    size="sm"
                    disabled={studio.busy || studio.steps.length === 0 || studio.leftOut !== null || studio.isShared}
                    onClick={() => studio.runTo(studio.steps.length - 1)}
                    title={
                      studio.isShared
                        ? "Shared steps run in a flow that calls them"
                        : (studio.leftOut ?? "Start the app afresh, and run every step of this flow")
                    }
                  >
                    <Play className="h-3 w-3" /> Run flow
                  </Button>
                )}
                <Button variant="outline" size="sm" disabled={studio.busy || path === null || studio.isShared} onClick={studio.start} title="Start the app afresh with this flow's setup, and run no steps: to try steps by hand">
                  {studio.starting ? (
                    <>
                      <Spinner className="h-3 w-3" /> Starting…
                    </>
                  ) : (
                    <>
                      <RotateCcw className="h-3 w-3" /> {studio.running ? "Restart app" : "Start app"}
                    </>
                  )}
                </Button>
                <Button
                  variant="outline"
                  size="sm"
                  disabled={!studio.dirty}
                  onClick={studio.save}
                  title={studio.dirty ? "Write this flow to its file" : "Nothing changed since it was saved"}
                >
                  <Save className="h-3 w-3" /> Save
                </Button>
                {path !== null && !studio.runInProgress && (
                  <FlowMenu studio={studio} path={path} onStarted={() => setView("runs")} />
                )}
                <Separator orientation="vertical" className="mx-1 h-4" />
              </>
            )}
            {view === "runs" && (
              <>
                <RunControls studio={studio} flows={flows} />
                <Separator orientation="vertical" className="mx-1 h-4" />
              </>
            )}
            <Button variant="ghost" size="icon" onClick={(e) => uncover(e.currentTarget, () => setDark(!dark))} title={dark ? "Light" : "Dark"}>
              {dark ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
            </Button>
          </div>
          <div
            aria-hidden="true"
            data-on={activity !== null || end !== undefined}
            data-end={end}
            className="run-line pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden bg-indigo-500/15"
          >
            {activity && done === null ? (
              <div className="activity-indeterminate-bar h-full w-1/3 bg-indigo-500" />
            ) : (
              <div className="run-line-fill h-full" style={{ transform: `scaleX(${Math.max(reached.current, 0.03)})` }} />
            )}
          </div>
        </header>

        {!studio.online && (
          <div role="alert" className="enter-strip shrink-0 border-b border-border bg-rose-500/10 px-3.5 py-2 text-xs text-rose-800 dark:text-rose-200">
            Studio's server doesn't answer. If it was stopped, run `rehearse studio` again for a new link. What is not saved is
            still here to copy.
          </div>
        )}
        {/* Only where it matters: flows that share their apps and setup share the app that runs. */}
        {other && view === "studio" && studio.sameSetup === false && (
          <div className="enter-strip flex shrink-0 items-center gap-3 border-b border-border bg-amber-500/10 px-3.5 py-1.5 text-xs text-amber-800 dark:text-amber-300">
            <span className="min-w-0">
              The app runs with the setup of {other}, and this flow's differs (its apps, devices, setup or variables).
            </span>
            <Button variant="outline" size="xs" className="ml-auto shrink-0" disabled={studio.busy} onClick={studio.start}>
              <RotateCcw className="h-3 w-3" /> Restart with this flow's
            </Button>
          </div>
        )}

        {view === "settings" ? (
          <SettingsView
            workspace={workspace}
            studio={studio}
            dark={dark}
            onRestart={() => {
              setView("studio");
              studio.start();
            }}
            onNewEnvironment={() => setAddingEnvironment(true)}
          />
        ) : view === "runs" ? (
          <HistoryView
            client={client}
            studio={studio}
            history={history}
            flows={flows}
            onOpenFlow={openFlow}
            onLook={(guide) => {
              // One whose look is changed and not saved stays open.
              if (!guides.dirty) guides.choose(guide);
              setView("guides");
            }}
          />
        ) : view === "guides" ? (
          <GuidesView guides={guides} studio={studio} />
        ) : (
          <main className="enter flex min-h-0 flex-1 flex-col gap-2 p-3">
            <div className="flex min-h-0 flex-1 gap-2">
              {collapsed.screen && (
                <Rail label="Screen" onClick={() => expand("screen")}>
                  <PanelLeftOpen className="h-3.5 w-3.5" />
                  <Smartphone className="h-3.5 w-3.5" />
                </Rail>
              )}
              <PanelGroup direction="horizontal" className="h-full min-w-0 flex-1">
                <Panel {...pane("screen")} defaultSize={40} minSize={18}>
                  <LiveScreen
                    studio={studio}
                    aim={aim}
                    hovered={hovered}
                    selected={selected}
                    onHover={setHovered}
                    onSelect={setSelected}
                    recording={recording && studio.running}
                    onRecording={setRecording}
                    onSecretSetup={(name) => {
                      setView("settings");
                      workspace.secret(name);
                    }}
                    onCollapse={collapse("screen")}
                  />
                </Panel>
                <PanelResizeHandle
                  className={cn("resize-handle", (collapsed.screen || (collapsed.editor && collapsed.workbench)) && "w-0 overflow-hidden")}
                />
                <Panel {...pane("editor")} defaultSize={34} minSize={22}>
                  <FlowEditor key={path} studio={studio} dark={dark} onCollapse={collapse("editor")} />
                </Panel>
                <PanelResizeHandle
                  className={cn("resize-handle", (collapsed.workbench || (collapsed.screen && collapsed.editor)) && "w-0 overflow-hidden")}
                />
                <Panel {...pane("workbench")} defaultSize={26} minSize={18}>
                  <Workbench
                    studio={studio}
                    aimed={aim?.element.ref ?? null}
                    hovered={hovered}
                    selected={selected}
                    onHover={setHovered}
                    onSelect={setSelected}
                    onCollapse={collapse("workbench")}
                  />
                </Panel>
              </PanelGroup>
              {collapsed.workbench && (
                <Rail label="Workbench" onClick={() => expand("workbench")}>
                  <PanelRightOpen className="h-3.5 w-3.5" />
                </Rail>
              )}
            </div>
            {collapsed.editor && (
              <Button
                variant="outline"
                onClick={() => expand("editor")}
                className="enter-pop h-9 w-full shrink-0 justify-start gap-2 rounded-xl border-border px-3.5 text-xs font-normal text-muted-foreground shadow-none hover:text-foreground"
              >
                <PanelBottomOpen className="h-3.5 w-3.5" /> Flow
              </Button>
            )}
          </main>
        )}
      </div>

      {creating && path !== null && (
        <NewFlow
          from={path}
          flows={[...taken, ...fresh]}
          onClose={() => setCreating(false)}
          onCreate={(name, file) => {
            setCreating(false);
            setView("studio");
            studio.createFlow(name, file);
          }}
        />
      )}
      {filing === "delete" && path !== null && (
        <DeleteFlow
          path={path}
          onClose={() => setFiling(null)}
          onDelete={() => {
            setFiling(null);
            studio.remove();
          }}
        />
      )}
      {(filing === "rename" || filing === "copy") && path !== null && (
        <FilePath
          title={filing === "rename" ? "Rename" : "Duplicate"}
          button={filing === "rename" ? "Rename" : "Duplicate"}
          from={path}
          taken={[...taken, ...fresh]}
          onClose={() => setFiling(null)}
          onDone={(file) => {
            setFiling(null);
            if (filing === "rename") studio.rename(file);
            else studio.copyTo(file);
          }}
        />
      )}
      {addingEnvironment && (
        <NewEnvironment
          taken={environments.map((e) => e.name)}
          own={environments.length === 0 ? null : environments.some((e) => e.file !== null)}
          onClose={() => setAddingEnvironment(false)}
          onCreate={(name, own) => {
            setAddingEnvironment(false);
            setView("settings");
            workspace.add(name, own);
          }}
        />
      )}
      {switching && (
        <SwitchWhileRunning
          name={switching}
          onClose={() => setSwitching(null)}
          onSwitch={() => {
            setSwitching(null);
            studio.switchTo(switching);
          }}
        />
      )}
      {leaving && path !== null && (
        <LeaveUnsaved
          path={path}
          onClose={() => setLeaving(null)}
          onLeave={() => {
            setLeaving(null);
            leaving();
          }}
        />
      )}
      <Toaster theme={dark ? "dark" : "light"} position="bottom-right" richColors closeButton />
    </div>
  );
}

function Entry({
  on,
  disabled,
  depth = 0,
  onClick,
  children,
}: {
  on: boolean;
  disabled?: boolean;
  /** How deep in the flows' tree it is. */
  depth?: number;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Button
      variant="ghost"
      data-on={on}
      disabled={disabled}
      onClick={onClick}
      style={depth > 0 ? { paddingLeft: `${0.5 + depth * 0.75}rem` } : undefined}
      className={cn(
        "relative h-auto w-full min-w-0 justify-start gap-2 px-2 py-1.5 text-left font-normal disabled:opacity-60",
        on
          ? "font-medium text-sidebar-accent-foreground hover:bg-transparent"
          : "text-muted-foreground hover:bg-sidebar-accent/60 hover:text-foreground",
      )}
    >
      {children}
    </Button>
  );
}

function Rail({ label, onClick, children }: { label: string; onClick: () => void; children: ReactNode }) {
  return (
    <Button
      variant="outline"
      onClick={onClick}
      title={`Show ${label}`}
      className="enter-pop h-full w-9 shrink-0 flex-col justify-start gap-3 rounded-xl border-border px-0 py-3 text-muted-foreground shadow-none hover:text-foreground"
    >
      {children}
      <span className="text-xs font-medium [writing-mode:vertical-rl]">{label}</span>
    </Button>
  );
}
