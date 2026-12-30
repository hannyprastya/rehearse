import type {
  Advice,
  Checked,
  Devices,
  FeedEvent,
  FinishedGuide,
  FlakyStep,
  FlowText,
  Found,
  Json,
  Looked,
  PastRun,
  PastRunFull,
  Problem,
  RunChoices,
  ScreenView,
  StartOptions,
  Step,
  StepReport,
  StudioInfo,
  Words,
  WorkspaceFile,
} from "./types";

export interface StudioClient {
  /** The built-in example, for working on the page itself with `pnpm dev`: nothing in it is real. */
  demo: boolean;
  info(): Promise<StudioInfo>;
  words(): Promise<Words>;
  /** The app's screen; `null` when it is still as `seen` says. */
  screen(app: string, seen?: string): Promise<ScreenView | null>;
  vars(): Promise<Record<string, Json>>;
  readFlow(path: string): Promise<FlowText>;
  /** Saves over the version last read, or as a new file when that is `null`; answers with the new version. */
  saveFlow(path: string, yaml: string, version: string | null): Promise<string>;
  /** Gives a file another place, over no other. */
  renameFlow(from: string, to: string): Promise<void>;
  deleteFlow(path: string, version: string): Promise<void>;
  /** A step's YAML as data; refused, with why, when it is no step. */
  readStep(yaml: string): Promise<Step>;
  /** Keeps a secret under a variable's name: in Studio's memory, and nowhere on the disk. */
  keepSecret(name: string, value: string): Promise<void>;
  /** Runs flows one after another from a fresh start; `follow` tells how it goes. */
  runFlows(paths: string[], choices?: RunChoices): Promise<void>;
  /** Runs one of the workspace's plans, as `rehearse test --plan` does. */
  runPlan(name: string, choices?: RunChoices): Promise<void>;
  stopFlows(): Promise<void>;
  checkFlow(yaml: string): Promise<Checked>;
  /** A file the workspace is written in: its own, when none is named. */
  workspace(file?: string): Promise<WorkspaceFile>;
  /** As `saveFlow`, and the workspace is gone by from then on. */
  saveWorkspace(file: string, yaml: string, version: string | null): Promise<string>;
  checkWorkspace(file: string, yaml: string): Promise<Problem[]>;
  /** Every flow, steps file and plan, as `rehearse check` checks them. */
  checkAll(): Promise<Found[]>;
  /** Switches running the last run again, when a file it uses is saved, on or off. */
  runAgain(on: boolean): Promise<void>;
  /** The app starts in this one from now on. */
  chooseEnvironment(name: string): Promise<void>;
  /** `run` when its steps are to be run, which its tags may forbid, and not only its app started. */
  startSession(path: string, yaml: string, run: boolean): Promise<void>;
  stopSession(): Promise<void>;
  step(step: Step | string): Promise<StepReport>;
  stopStep(): Promise<void>;
  /** The log so far, then all that happens, until the answer is called. `onLine` tells whether the server answers. */
  follow(onEvent: (e: FeedEvent) => void, onLine: (there: boolean) => void): () => void;
  runs(): Promise<PastRun[]>;
  run(run: string): Promise<PastRunFull>;
  runFile(run: string, path: string): Promise<Blob>;
  /** Opens in this machine's own app a file a past run wrote (its folder, when `path` is ""), or with no run a guide's. */
  show(run: string | null, path: string): Promise<void>;
  /** The video guides there are, and which one's video is being drawn. */
  guides(): Promise<{ guides: FinishedGuide[]; drawing: string | null }>;
  /**
   * How a finished guide would look with these texts for its flow and its workspace, saved or not:
   * nothing is changed but the page it is shown on, which takes the place of the one before.
   */
  lookAt(guide: string, flow: string, workspace: string): Promise<Looked>;
  /** Draws a guide's video again, as `rehearse guide --render` does; `follow` tells how it goes. */
  drawGuide(guide: string): Promise<void>;
  stopDrawing(): Promise<void>;
  /** Prints a past run's report to `report.pdf` beside it; answers with that name. */
  reportPdf(run: string): Promise<string>;
  devices(): Promise<Devices>;
  /** Boots an emulator, the one named or else the first, and answers once it is ready with its serial. */
  /** Boots an emulator, as `rehearse devices start` does with the same three choices. */
  startDevice(name?: string, how?: StartOptions): Promise<string>;
  /** Puts back what runs that were killed left on devices; answers with what was done. */
  restoreDevices(): Promise<string[]>;
  flaky(): Promise<FlakyStep[]>;
  chat(asked: string, flow: string, talk: string, app: string): Promise<Advice>;
  startAgent(goal: string, app: string): Promise<void>;
  stopAgent(): Promise<void>;
}

/** An answer that was not the one asked for. */
export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    /** The file's version on the disk, when a save found another than it knew. */
    readonly version?: string | null,
  ) {
    super(message);
  }
}

const KEPT = "rehearse-token";

/**
 * The run's token: from the link, whose `#token=…` is taken off the address at
 * once, else as this tab kept it when the page was loaded again.
 */
function token(): string | null {
  const given = new URLSearchParams(window.location.hash.slice(1)).get("token");
  if (given) {
    window.history.replaceState(null, "", window.location.pathname);
    window.sessionStorage.setItem(KEPT, given);
    return given;
  }
  return window.sessionStorage.getItem(KEPT);
}

/** The server's answers, or why there is no server to ask. */
export async function connect(): Promise<StudioClient> {
  const given = token();
  if (!given) {
    if (import.meta.env.DEV) return (await import("../demo/client")).demoClient();
    throw new ApiError("This page has no link to a session.", 401);
  }
  const client = live(given);
  await client.info();
  return client;
}

export function live(token: string): StudioClient {
  async function ask(path: string, init: RequestInit = {}): Promise<Response> {
    let res: Response;
    try {
      res = await fetch(`/api/${path}`, { ...init, headers: { "X-Rehearse-Token": token } });
    } catch {
      throw new ApiError("Studio's server doesn't answer. Is `rehearse studio` still running?", 0);
    }
    if (res.ok) return res;
    const said = (await res.json().catch(() => ({}))) as { message?: string; version?: string | null };
    throw new ApiError(said.message ?? `The server answered ${res.status}.`, res.status, said.version);
  }
  const get = async <T>(path: string) => (await (await ask(path)).json()) as T;
  const send = async <T>(method: string, path: string, body?: unknown) =>
    (await (await ask(path, { method, body: body === undefined ? undefined : JSON.stringify(body) })).json()) as T;
  const q = (o: Record<string, string | undefined>) =>
    Object.entries(o)
      .filter(([, v]) => v !== undefined)
      .map(([k, v]) => `${k}=${encodeURIComponent(v as string)}`)
      .join("&");

  return {
    demo: false,
    info: () => get("info"),
    words: () => get("words"),
    screen: async (app, seen) => {
      const s = await get<ScreenView | { unchanged: true }>(`screen?${q({ app, seen })}`);
      return "unchanged" in s ? null : s;
    },
    vars: () => get("vars"),
    readFlow: (path) => get(`flow?${q({ path })}`),
    saveFlow: async (path, yaml, version) =>
      (await send<{ version: string }>("PUT", "flow", { path, yaml, version })).version,
    renameFlow: async (from, to) => void (await send("POST", "flow/rename", { from, to })),
    deleteFlow: async (path, version) => void (await send("DELETE", `flow?${q({ path, version })}`)),
    readStep: (yaml) => send("POST", "step/read", { yaml }),
    keepSecret: async (name, value) => void (await send("PUT", "secret", { name, value })),
    runFlows: async (paths, choices) => void (await send("POST", "run", { paths, choices })),
    runPlan: async (plan, choices) => void (await send("POST", "run", { plan, choices })),
    stopFlows: async () => void (await send("DELETE", "run")),
    checkFlow: (yaml) => send("POST", "flow/check", { yaml }),
    workspace: (file) => get(`workspace?${q({ file })}`),
    saveWorkspace: async (file, yaml, version) =>
      (await send<{ version: string }>("PUT", "workspace", { file, yaml, version })).version,
    checkWorkspace: (file, yaml) => send("POST", "workspace/check", { file, yaml }),
    checkAll: () => send("POST", "check"),
    runAgain: async (on) => {
      await send("PUT", "run/again", { on });
    },
    chooseEnvironment: async (name) => void (await send("PUT", "environment", { name })),
    startSession: async (path, yaml, run) => void (await send("POST", "session", { path, yaml, run })),
    stopSession: async () => void (await send("DELETE", "session")),
    step: (step) => send("POST", "step", { step }),
    stopStep: async () => void (await send("DELETE", "step")),
    follow(onEvent, onLine) {
      const stop = new AbortController();
      /** The last line told: the server gives the whole log again to each new connection. */
      let told = 0;
      const read = async () => {
        // `EventSource` can't send the token's header, so the stream is read by hand.
        const res = await ask("events", { signal: stop.signal });
        onLine(true);
        // Whatever happened while there was no line.
        onEvent({ type: "session" });
        const reader = res.body?.pipeThrough(new TextDecoderStream()).getReader();
        let rest = "";
        for (;;) {
          const { value, done } = (await reader?.read()) ?? { done: true, value: undefined };
          if (done) return;
          const events = (rest + value).split("\n\n");
          rest = events.pop() ?? "";
          for (const text of events) {
            if (!text.startsWith("data: ")) continue;
            const e = JSON.parse(text.slice(6)) as FeedEvent;
            if (e.type === "log") {
              if (e.id <= told) continue;
              told = e.id;
            }
            onEvent(e);
          }
        }
      };
      void (async () => {
        // A line is lost when the machine sleeps, though the server goes on: only one that
        // can't be had again means that it has stopped.
        for (let failed = 0; !stop.signal.aborted; ) {
          try {
            await read();
            failed = 0;
          } catch {
            if (++failed === 3) onLine(false);
          }
          await new Promise((r) => window.setTimeout(r, 1000));
        }
      })();
      return () => stop.abort();
    },
    runs: () => get("runs"),
    run: (run) => get(`runs/one?${q({ run })}`),
    runFile: async (run, path) => (await ask(`runs/file?${q({ run, path })}`)).blob(),
    show: async (run, path) => void (await send("POST", "show", { run: run ?? undefined, path })),
    guides: () => get("guides"),
    lookAt: (guide, flow, workspace) => send("POST", "guides/look", { guide, flow, workspace }),
    drawGuide: async (guide) => void (await send("POST", "guides/draw", { guide })),
    stopDrawing: async () => void (await send("DELETE", "guides/draw")),
    reportPdf: async (run) => (await send<{ path: string }>("POST", "runs/pdf", { run })).path,
    devices: () => get("devices"),
    startDevice: async (name, how) =>
      (await send<{ serial: string }>("POST", "devices/start", { name, ...how })).serial,
    restoreDevices: async () => (await send<{ said: string[] }>("POST", "devices/restore", {})).said,
    flaky: () => get("flaky"),
    chat: (asked, flow, talk, app) => send("POST", "ai/chat", { asked, flow, talk, app }),
    startAgent: async (goal, app) => void (await send("POST", "ai/agent", { goal, app })),
    stopAgent: async () => void (await send("DELETE", "ai/agent")),
  };
}
