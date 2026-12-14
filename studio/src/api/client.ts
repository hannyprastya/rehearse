import type {
  Advice,
  FeedEvent,
  FlakyStep,
  FlowText,
  Json,
  PastRun,
  PastRunFull,
  Problem,
  ScreenView,
  Step,
  StepReport,
  StudioInfo,
  Words,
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
  checkFlow(yaml: string): Promise<Problem[]>;
  startSession(path: string, yaml: string): Promise<void>;
  stopSession(): Promise<void>;
  step(step: Step | string): Promise<StepReport>;
  /** The log so far, then all that happens, until the answer is called. `onLost` when the server is gone. */
  follow(onEvent: (e: FeedEvent) => void, onLost: () => void): () => void;
  runs(): Promise<PastRun[]>;
  run(run: string): Promise<PastRunFull>;
  runFile(run: string, path: string): Promise<Blob>;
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

function live(token: string): StudioClient {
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
    checkFlow: (yaml) => send("POST", "flow/check", { yaml }),
    startSession: async (path, yaml) => void (await send("POST", "session", { path, yaml })),
    stopSession: async () => void (await send("DELETE", "session")),
    step: (step) => send("POST", "step", { step }),
    follow(onEvent, onLost) {
      const stop = new AbortController();
      void (async () => {
        try {
          // `EventSource` can't send the token's header, so the stream is read by hand.
          const res = await ask("events", { signal: stop.signal });
          const reader = res.body?.pipeThrough(new TextDecoderStream()).getReader();
          let rest = "";
          for (;;) {
            const { value, done } = (await reader?.read()) ?? { done: true, value: undefined };
            if (done) break;
            const events = (rest + value).split("\n\n");
            rest = events.pop() ?? "";
            for (const e of events) if (e.startsWith("data: ")) onEvent(JSON.parse(e.slice(6)) as FeedEvent);
          }
        } catch {
          // Told below, unless it was this page that stopped it.
        }
        if (!stop.signal.aborted) onLost();
      })();
      return () => stop.abort();
    },
    runs: () => get("runs"),
    run: (run) => get(`runs/one?${q({ run })}`),
    runFile: async (run, path) => (await ask(`runs/file?${q({ run, path })}`)).blob(),
    flaky: () => get("flaky"),
    chat: (asked, flow, talk, app) => send("POST", "ai/chat", { asked, flow, talk, app }),
    startAgent: async (goal, app) => void (await send("POST", "ai/agent", { goal, app })),
    stopAgent: async () => void (await send("DELETE", "ai/agent")),
  };
}
