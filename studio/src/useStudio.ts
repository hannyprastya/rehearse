/** What the page knows and can do: the session, the flow being written, and what came of each step. */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, type StudioClient } from "./api/client";
import type {
  Failure,
  FittingStep,
  Json,
  LogLine,
  Problem,
  Proposal,
  ScreenView,
  SessionState,
  Step,
  StepStatus,
  StudioInfo,
  Words,
} from "./api/types";
import { addStep, newFlow, stepsOf, writeStep } from "./flow/yaml";

export interface StepResult {
  /** The step's text when it ran: once it is edited, the result is no longer its own. */
  text: string;
  status: StepStatus | "running";
  ms?: number;
  failure?: Failure;
}

export interface Notice {
  kind: "error" | "info";
  text: string;
  actions?: Array<{ label: string; run: () => void }>;
}

export interface Message {
  id: number;
  from: "person" | "model" | "agent";
  text: string;
  proposals?: Proposal[];
  turn?: { n: number; step: string; status: StepStatus; failure?: Failure | null };
}

export const SYSTEM = "system";
/** How often the app's screen is looked at again, in milliseconds. */
const LOOK = 1000;
/** How often the open flow and the list of flows are read again, in case another program changed them. */
const FILES = 2000;
const LOG_KEPT = 2000;

export type Studio = ReturnType<typeof useStudio>;

export function useStudio(client: StudioClient) {
  const [info, setInfo] = useState<StudioInfo | null>(null);
  const [words, setWords] = useState<Words | null>(null);
  /** Whether Studio's server answers. */
  const [online, setOnline] = useState(true);
  const [notice, setNotice] = useState<Notice | null>(null);

  const [path, setPath] = useState<string | null>(null);
  const [yaml, setYaml] = useState("");
  const [saved, setSaved] = useState<{ yaml: string; version: string | null }>({ yaml: "", version: null });
  const [problems, setProblems] = useState<Problem[]>([]);
  /** Why the flow would not run here, by its tags. */
  const [leftOut, setLeftOut] = useState<string | null>(null);
  const [results, setResults] = useState<Record<number, StepResult>>({});

  const [app, setApp] = useState("app");
  const [screen, setScreen] = useState<ScreenView | null>(null);
  /** Why the screen shown is not the app's of now, when the last look failed. */
  const [stale, setStale] = useState<string | null>(null);
  const [vars, setVars] = useState<Record<string, Json>>({});
  const [log, setLog] = useState<LogLine[]>([]);

  /** What the page itself is waiting for: a step, or a run of them. */
  const [busy, setBusy] = useState(false);
  const stopRun = useRef(false);
  /** Counts the app's starts: what a step of an earlier one comes to says nothing of this one. */
  const starts = useRef(0);
  const [messages, setMessages] = useState<Message[]>([]);
  const [thinking, setThinking] = useState(false);
  const [agentBusy, setAgentBusy] = useState(false);
  const nextId = useRef(0);

  // What callbacks need as it is now, not as it was when they were made.
  const now = useRef({ path, yaml, saved, app, screen });
  now.current = { path, yaml, saved, app, screen };

  const session: SessionState = info?.session ?? { state: "none" };
  const running = session.state === "running";
  const dirty = path !== null && (yaml !== saved.yaml || saved.version === null);
  const steps = useMemo(() => stepsOf(yaml), [yaml]);

  const fail = useCallback((e: unknown) => {
    setNotice({ kind: "error", text: e instanceof Error ? e.message : String(e) });
  }, []);

  /** Sets the text at once, so what follows in the same breath builds on it. */
  const edit = useCallback((text: string) => {
    now.current.yaml = text;
    setYaml(text);
  }, []);

  const refreshInfo = useCallback(async () => {
    const i = await client.info();
    setInfo(i);
    setAgentBusy(i.ai.busy);
    return i;
  }, [client]);

  const look = useCallback(
    async (which?: string, always = false) => {
      const target = which ?? now.current.app;
      const seen = now.current.screen;
      try {
        const s = await client.screen(target, !always && seen?.app === target ? seen.seen : undefined);
        if (now.current.app !== target) return;
        if (s) setScreen(s);
        setStale(null);
      } catch (e) {
        setStale(e instanceof Error ? e.message : String(e));
        throw e;
      }
    },
    [client],
  );

  const open = useCallback(
    async (p: string) => {
      try {
        const f = await client.readFlow(p);
        setPath(f.path);
        edit(f.yaml);
        setSaved({ yaml: f.yaml, version: f.version });
        setResults({});
        setNotice(null);
      } catch (e) {
        fail(e);
      }
    },
    [client, edit, fail],
  );

  // As the page opens: what there is, and the flow the session is of, else the first.
  useEffect(() => {
    void (async () => {
      try {
        const [i, w] = await Promise.all([refreshInfo(), client.words()]);
        setWords(w);
        const first = "flow" in i.session ? i.session.flow : i.flows[0];
        if (first) await open(first);
      } catch (e) {
        fail(e);
      }
    })();
  }, [client, refreshInfo, open, fail]);

  // The session started, or ended: whose apps there are now.
  const apps = session.state === "running" ? session.apps.join("\n") : "";
  useEffect(() => {
    setScreen(null);
    setStale(null);
    if (!apps) return;
    const first = apps.split("\n")[0];
    now.current.app = first;
    setApp(first);
    look(first, true).catch(fail);
    client.vars().then(setVars, fail);
  }, [apps, session.state, client, look, fail]);

  const record = useCallback(
    (step: Step, status: StepStatus) => {
      const line = writeStep(step);
      const r = addStep(now.current.yaml, line);
      edit(r.text);
      const text = stepsOf(r.text)[r.index]?.text ?? line;
      setResults((all) => ({ ...all, [r.index]: { text, status } }));
    },
    [edit],
  );

  useEffect(
    () =>
      client.follow(
        (e) => {
          if (e.type === "log") setLog((all) => [...all.slice(-LOG_KEPT + 1), e]);
          else if (e.type === "session") refreshInfo().catch(fail);
          else {
            const id = nextId.current++;
            if (e.end) {
              setAgentBusy(false);
              const how = { done: "Done. ", stuck: "Stuck. ", stopped: "", failed: "The agent stopped: " }[e.end];
              setMessages((all) => [...all, { id, from: "agent", text: how + (e.text ?? "") }]);
            } else {
              const step = e.written ? writeStep(e.written) : (e.text ?? "");
              const turn = { n: e.turn ?? 0, step, status: e.status ?? "passed", failure: e.failure };
              setMessages((all) => [...all, { id, from: "agent", text: e.why ?? "", turn }]);
              try {
                if (e.written) record(e.written, turn.status);
              } catch (x) {
                fail(x);
              }
            }
            look().catch(() => {});
            client.vars().then(setVars, () => {});
          }
        },
        setOnline,
      ),
    [client, refreshInfo, record, look, fail],
  );

  // The flow, live too: an editor, or Claude Code working beside Studio, may write it. What
  // the person has not saved is never replaced: a save says so, and lets them choose.
  useEffect(() => {
    if (path === null) return;
    let over = false;
    let timer = 0;
    let turn = 0;
    const again = async () => {
      const at = now.current;
      if (!document.hidden) {
        try {
          if (at.saved.version !== null) {
            const f = await client.readFlow(path);
            const same = now.current.path === path && now.current.yaml === at.saved.yaml;
            if (!over && same && f.version !== at.saved.version && now.current.saved === at.saved) {
              edit(f.yaml);
              setSaved({ yaml: f.yaml, version: f.version });
            }
          }
          // The whole folder is looked through for these, so less often.
          if (++turn % 5 === 0) await refreshInfo();
        } catch {
          // Gone from the disk, or no server: a save, or the feed, says so.
        }
      }
      if (!over) timer = window.setTimeout(again, FILES);
    };
    timer = window.setTimeout(again, FILES);
    return () => {
      over = true;
      window.clearTimeout(timer);
    };
  }, [client, path, edit, refreshInfo]);

  // The screen, live. The device's own screens are read only when asked for: that can take seconds.
  useEffect(() => {
    if (!running || app === SYSTEM) return;
    let over = false;
    let timer = 0;
    const again = async () => {
      if (!document.hidden) await look().catch(() => {});
      if (!over) timer = window.setTimeout(again, LOOK);
    };
    timer = window.setTimeout(again, LOOK);
    return () => {
      over = true;
      window.clearTimeout(timer);
    };
  }, [running, app, look]);

  useEffect(() => {
    if (path === null) return;
    let current = true;
    const t = window.setTimeout(
      () =>
        client.checkFlow(yaml).then(
          (c) => {
            if (!current) return;
            // The same problems are left be, so the marks in the editor stay where they moved to.
            setProblems((p) => (JSON.stringify(p) === JSON.stringify(c.problems) ? p : c.problems));
            setLeftOut(c.leftOut);
          },
          () => {},
        ),
      250,
    );
    return () => {
      current = false;
      window.clearTimeout(t);
    };
    // `info`, since what is right depends on the workspace and its environment too.
  }, [client, path, yaml, info]);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const save = useCallback(
    async (over?: string | null) => {
      const { path: p, yaml: text, saved: known } = now.current;
      if (p === null) return;
      try {
        const version = await client.saveFlow(p, text, over === undefined ? known.version : over);
        setSaved({ yaml: text, version });
        setNotice(null);
        await refreshInfo();
      } catch (e) {
        if (!(e instanceof ApiError) || e.version === undefined) return fail(e);
        const there = e.version;
        setNotice({
          kind: "error",
          text: `${e.message}. Nothing was saved.`,
          actions: [
            { label: "Save mine over it", run: () => void save(there) },
            ...(there === null ? [] : [{ label: "Open the one on the disk", run: () => void open(p) }]),
          ],
        });
      }
    },
    [client, refreshInfo, fail, open],
  );

  const start = useCallback(async (run = false) => {
    const { path: p, yaml: text } = now.current;
    if (p === null) return false;
    setNotice(null);
    setResults({});
    starts.current++;
    try {
      await client.startSession(p, text, run);
      const i = await refreshInfo();
      return i.session.state === "running";
    } catch (e) {
      // The screen's place shows why it did not start.
      if (!(e instanceof ApiError && e.status === 409)) fail(e);
      await refreshInfo().catch(() => {});
      return false;
    }
  }, [client, refreshInfo, fail]);

  /** Takes a step, and shows what came of it. Gives the step as the flow should hold it, if it passed. */
  const take = useCallback(
    async (step: Step | string, show: (r: Omit<StepResult, "text">) => void) => {
      const began = performance.now();
      show({ status: "running" });
      try {
        const r = await client.step(step);
        show({ status: r.status, ms: Math.round(performance.now() - began), failure: r.failure });
        // Not waited for: a slow picture must not hold up the next step.
        look().catch(() => {});
        client.vars().then(setVars, () => {});
        return r;
      } catch (e) {
        const message = e instanceof Error ? e.message : String(e);
        show({ status: "failed", failure: { code: "bad_flow", message } });
        return null;
      }
    },
    [client, look],
  );

  /** Takes a step on the screen, and adds it to the flow if it passes. */
  const runAndAdd = useCallback(
    async (step: Step) => {
      setBusy(true);
      setNotice(null);
      try {
        const r = await take(step, (x) => {
          if (x.status !== "failed") return;
          const near = x.failure?.nearest?.length ? ` Nearest: ${x.failure.nearest.join("; ")}` : "";
          setNotice({ kind: "error", text: `${writeStep(step)} failed, so it was not added. ${x.failure?.message ?? ""}${near}` });
        });
        if (r && r.status !== "failed") record(r.written ?? step, r.status);
      } catch (e) {
        fail(e);
      } finally {
        setBusy(false);
      }
    },
    [take, record, fail],
  );

  const add = useCallback(
    (step: Step) => {
      try {
        edit(addStep(now.current.yaml, writeStep(step)).text);
      } catch (e) {
        fail(e);
      }
    },
    [edit, fail],
  );

  const runStep = useCallback(
    async (index: number) => {
      const s = stepsOf(now.current.yaml)[index];
      if (!s) return false;
      const of = starts.current;
      const r = await take(s.text, (x) => {
        if (starts.current === of) setResults((all) => ({ ...all, [index]: { ...x, text: s.text } }));
      });
      return starts.current === of && r !== null && r.status !== "failed";
    },
    [take],
  );

  const runOne = useCallback(
    async (index: number) => {
      setBusy(true);
      await runStep(index);
      setBusy(false);
    },
    [runStep],
  );

  /** From a fresh start, the steps up to this one, stopping at the first that fails. */
  const runTo = useCallback(
    async (last: number) => {
      setBusy(true);
      stopRun.current = false;
      if (await start(true)) {
        for (let i = 0; i <= last && !stopRun.current; i++) if (!(await runStep(i))) break;
      }
      setBusy(false);
    },
    [start, runStep],
  );

  /** The app starts in another environment from now on: at once, if it was running or had failed to. */
  const switchTo = useCallback(
    async (name: string) => {
      stopRun.current = true;
      try {
        const before = (await refreshInfo()).session.state;
        await client.chooseEnvironment(name);
        await refreshInfo();
        if (before !== "none" && before !== "ended") await start();
      } catch (e) {
        fail(e);
      }
    },
    [client, refreshInfo, start, fail],
  );

  const createFlow = useCallback(
    (name: string, file: string) => {
      setPath(file);
      edit(newFlow(now.current.yaml, name));
      setSaved({ yaml: "", version: null });
      setResults({});
      setNotice(null);
    },
    [edit],
  );

  const pickApp = useCallback(
    (a: string) => {
      now.current.app = a;
      setApp(a);
      setScreen(null);
      look(a, true).catch(fail);
    },
    [look, fail],
  );

  const ask = useCallback(
    async (text: string) => {
      const talk = messages
        .slice(-12)
        .map((m) => `${m.from}: ${m.text}${m.turn ? ` (${m.turn.step}: ${m.turn.status})` : ""}`)
        .join("\n");
      setMessages((all) => [...all, { id: nextId.current++, from: "person", text }]);
      setThinking(true);
      try {
        const a = await client.chat(text, now.current.yaml, talk, now.current.app);
        setMessages((all) => [...all, { id: nextId.current++, from: "model", text: a.text, proposals: a.steps }]);
      } catch (e) {
        fail(e);
      } finally {
        setThinking(false);
      }
    },
    [client, messages, fail],
  );

  const setGoal = useCallback(
    async (text: string) => {
      setMessages((all) => [...all, { id: nextId.current++, from: "person", text: `Goal: ${text}` }]);
      setAgentBusy(true);
      try {
        await client.startAgent(text, now.current.app);
      } catch (e) {
        setAgentBusy(false);
        fail(e);
      }
    },
    [client, fail],
  );

  return {
    client,
    info,
    session,
    running,
    words,
    online,
    notice,
    dismiss: () => setNotice(null),
    path,
    yaml,
    edit,
    dirty,
    steps,
    problems,
    leftOut,
    results,
    environments: info?.environments ?? { all: [], chosen: null },
    switchTo: (name: string) => void switchTo(name),
    /** Whether an agent may take steps where the app runs now. */
    agents: session.state !== "running" || session.agents,
    app,
    /** The apps whose screens can be shown, and the device's own where it has any to show. */
    apps:
      session.state === "running"
        ? [...session.apps, ...(["android", "windows"].includes(session.platform) ? [SYSTEM] : [])]
        : [],
    pickApp,
    stale,
    screen,
    look: () => void look(undefined, true).catch(fail),
    vars,
    log,
    /** Nothing else may touch the app now. */
    busy: busy || agentBusy || session.state === "starting",
    runInProgress: busy,
    stopRun: () => {
      stopRun.current = true;
    },
    open,
    refreshInfo: () => void refreshInfo().catch(fail),
    save: () => void save(),
    start: () => void start(),
    stopSession: () => void client.stopSession().catch(fail),
    runAndAdd: (s: Step) => void runAndAdd(s),
    add,
    runOne: (i: number) => void runOne(i),
    runTo: (i: number) => void runTo(i),
    createFlow,
    messages,
    thinking,
    agentBusy,
    ask: (t: string) => void ask(t),
    setGoal: (t: string) => void setGoal(t),
    stopAgent: () => void client.stopAgent().catch(fail),
  };
}

export type { FittingStep };
