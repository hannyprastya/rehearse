/** What the page knows and can do: the session, the flow being written, and what came of each step. */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ApiError, type StudioClient } from "./api/client";
import type {
  Failure,
  FittingStep,
  Found,
  Json,
  LogLine,
  Problem,
  Proposal,
  RunChoices,
  ScreenView,
  SessionState,
  Step,
  StepStatus,
  StudioInfo,
  Words,
} from "./api/types";
import { chooserAfter } from "./lib/fitting";
import {
  hasKey,
  insertStep,
  moveStep,
  newFlow,
  removeSteps,
  replaceStep,
  setUnder,
  stepsFile,
  stepsOf,
  withSelector,
  writeStep,
} from "./flow/yaml";
import { drawn, type Drawing } from "./lib/look";
import { notifyError, notifyInfo, notifySuccess } from "./lib/notify";

export interface StepResult {
  /** The step's text when it ran: once it is edited, the result is no longer its own. */
  text: string;
  status: StepStatus | "running";
  ms?: number;
  failure?: Failure;
}

/** Summary of the last single-flow run in Write a flow, kept until the next run or flow switch. */
export interface RunOutcome {
  status: "passed" | "failed" | "stopped";
  passed: number;
  total: number;
  failedStep?: number;
  message?: string;
  ms: number;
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

/** Several flows run together: each as it starts and ends. */
export interface Batch {
  running: boolean;
  flows: Array<{ file: string; status?: string; ms?: number; message?: string | null; attempt?: number }>;
  /** Expected number of flows in this batch, when known from the button that started it. */
  total?: number;
  /** Once it is over: what it came to, or why it could not run. */
  said?: string;
  /** Extra lines worth keeping visible after the run ends (left-out flows or guide notes). */
  notes?: string[];
  run?: string;
  /** The plan it runs, when it is one. */
  plan?: string;
  /** The guides it wrote, and the videos and PDFs made from them, by their paths in the guides folder. */
  guides?: string[];
  /** A guide is being written: it takes longer, as its video or PDF is made after the flows. */
  guide?: boolean;
}

/** The step an element is being chosen for, on the screen: the one it touches, or one its pictures cover. */
export interface Pointing {
  step: number;
  cover?: boolean;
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

  const [path, setPath] = useState<string | null>(null);
  const [yaml, setYaml] = useState("");
  const [saved, setSaved] = useState<{ yaml: string; version: string | null }>({ yaml: "", version: null });
  const [problems, setProblems] = useState<Problem[]>([]);
  /** Why the flow would not run here, by its tags. */
  const [leftOut, setLeftOut] = useState<string | null>(null);
  /** Whether the app running, started from another flow, serves the open one as it is. */
  const [sameSetup, setSameSetup] = useState<boolean | null>(null);
  const [results, setResults] = useState<Record<number, StepResult>>({});
  const [lastRun, setLastRun] = useState<RunOutcome | null>(null);
  /** How many steps the run going on takes, when it is a run from the start. */
  const [runTotal, setRunTotal] = useState<number | null>(null);

  /** The steps chosen in the list, from one to another: a new one goes after them. */
  const [chosen, setChosen] = useState<{ from: number; to: number } | null>(null);
  /** The step being pointed at another element, by a click on the screen. */
  const [pointing, setPointing] = useState<Pointing | null>(null);
  const [batch, setBatch] = useState<Batch | null>(null);
  const [drawing, setDrawing] = useState<Drawing | null>(null);

  const [app, setApp] = useState("app");
  const [screen, setScreen] = useState<ScreenView | null>(null);
  /** Why the screen shown is not the app's of now, when the last look failed. */
  const [stale, setStale] = useState<string | null>(null);
  const [vars, setVars] = useState<Record<string, Json>>({});
  const [log, setLog] = useState<LogLine[]>([]);

  /** What the page itself is waiting for: a step, or a run of them. */
  const [busy, setBusy] = useState(false);
  /** The step that gives a file to the chooser a click opened in the app, until it is taken or another is. */
  const [chooser, setChooser] = useState<FittingStep | null>(null);
  /** Starting or restarting the app session, before the server's next status arrives. */
  const [startingApp, setStartingApp] = useState(false);
  /** Manually refreshing the live screen. */
  const [looking, setLooking] = useState(false);
  const [stoppingRun, setStoppingRun] = useState(false);
  const [stoppingBatch, setStoppingBatch] = useState(false);
  const [stoppingSession, setStoppingSession] = useState(false);
  const [stoppingAgent, setStoppingAgent] = useState(false);
  const stoppingBatchRef = useRef(false);
  const stopRun = useRef(false);
  /** Counts the app's starts: what a step of an earlier one comes to says nothing of this one. */
  const starts = useRef(0);
  const [messages, setMessages] = useState<Message[]>([]);
  const [thinking, setThinking] = useState(false);
  const [agentBusy, setAgentBusy] = useState(false);
  const nextId = useRef(0);

  // What callbacks need as it is now, not as it was when they were made.
  const now = useRef({ path, yaml, saved, app, screen, chosen, vars });
  now.current = { path, yaml, saved, app, screen, chosen, vars };

  const session: SessionState = info?.session ?? { state: "none" };
  const running = session.state === "running";
  const dirty = path !== null && (yaml !== saved.yaml || saved.version === null);
  const steps = useMemo(() => stepsOf(yaml), [yaml]);

  const fail = useCallback((e: unknown) => {
    notifyError(e instanceof Error ? e.message : String(e));
  }, []);

  /** Sets the text at once, so what follows in the same breath builds on it. */
  const edit = useCallback((text: string) => {
    now.current.yaml = text;
    setYaml(text);
  }, []);

  /** What Check all found, once asked: kept true after each change the page makes (a save, a
   * rename, a delete), so its marks never go stale. `null` until Check all is first used. */
  const [found, setFound] = useState<Found[] | null>(null);
  const checking = useRef(false);
  const checkAll = useCallback(async () => {
    checking.current = true;
    const f = await client.checkAll();
    setFound(f);
    return f;
  }, [client]);

  const refreshInfo = useCallback(async () => {
    const i = await client.info();
    setInfo(i);
    setAgentBusy(i.ai.busy);
    if (checking.current) void client.checkAll().then(setFound, () => undefined);
    return i;
  }, [client]);

  /** Where the editor goes once a flow opens: a problem's line. A new object each time, so the same line twice is gone to twice. */
  const [goTo, setGoTo] = useState<{ line: number } | null>(null);
  const goToLine = useCallback((line: number) => setGoTo({ line }), []);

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
    async (p: string, line?: number) => {
      try {
        const f = await client.readFlow(p);
        setPath(f.path);
        edit(f.yaml);
        setSaved({ yaml: f.yaml, version: f.version });
        setResults({});
        setLastRun(null);
        setChosen(null);
        setPointing(null);
        setGoTo(line === undefined ? null : { line });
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
    setChooser(null);
    if (!apps) return;
    const first = apps.split("\n")[0];
    now.current.app = first;
    setApp(first);
    look(first, true).catch(fail);
    client.vars().then(setVars, fail);
  }, [apps, session.state, client, look, fail]);

  /** Changes the steps, each one's result going where it goes: `where` gives a step's place after. */
  const rearrange = useCallback(
    (text: string, where: (index: number) => number | null) => {
      edit(text);
      setPointing(null);
      setResults((all) => {
        const out: Record<number, StepResult> = {};
        for (const [i, r] of Object.entries(all)) {
          const to = where(Number(i));
          if (to !== null) out[to] = r;
        }
        return out;
      });
    },
    [edit],
  );

  /** Puts a step after those chosen, else at the end, and gives its place. */
  const put = useCallback(
    (step: Step): number => {
      const { yaml: text, chosen: at } = now.current;
      const count = stepsOf(text).length;
      const index = at ? Math.min(at.to + 1, count) : count;
      rearrange(insertStep(text, index, writeStep(step)), (i) => (i < index ? i : i + 1));
      if (at) {
        // The next goes after this one, so steps recorded in a row stay in their order.
        now.current.chosen = { from: index, to: index };
        setChosen(now.current.chosen);
      }
      return index;
    },
    [rearrange],
  );

  const record = useCallback(
    (step: Step, status: StepStatus) => {
      const index = put(step);
      const text = stepsOf(now.current.yaml)[index]?.text;
      if (text !== undefined) setResults((all) => ({ ...all, [index]: { text, status } }));
    },
    [put],
  );

  useEffect(
    () =>
      client.follow(
        (e) => {
          if (e.type === "log") setLog((all) => [...all.slice(-LOG_KEPT + 1), e]);
          else if (e.type === "session") refreshInfo().catch(fail);
          else if (e.type === "guide") {
            setDrawing((d) => drawn(d, e));
            if (e.state === "done") notifySuccess(`Drew guides/${e.guide}/guide.mp4`);
          } else if (e.type === "run") {
            if (e.state === "started") {
              stoppingBatchRef.current = false;
              setStoppingBatch(false);
            } else if (e.state === "failed") {
              stoppingBatchRef.current = false;
              setStoppingBatch(false);
              notifyError(e.message);
            } else if (e.state === "done") {
              const wasStopped = stoppingBatchRef.current;
              stoppingBatchRef.current = false;
              setStoppingBatch(false);
              const { passed, failed } = e.ran;
              if (wasStopped) {
                notifyInfo(`Run stopped (${passed} passed, ${failed} failed)`);
              } else if (failed === 0) {
                notifySuccess(`Run passed: ${passed} ${passed === 1 ? "flow" : "flows"}`);
              } else {
                notifyError(`Run finished: ${passed} passed, ${failed} failed`);
              }
            }
            setBatch((b) => {
              const flows = b?.flows ?? [];
              const plan = b?.plan;
              const guide = b?.guide;
              const total = b?.total;
              if (e.state === "started") return { running: true, flows: [], total, plan, guide };
              if (e.state === "failed") return { running: false, flows, total, said: e.message, plan };
              if (e.state === "done") {
                const { passed, failed, flaky, leftOut, run, guides, said: made } = e.ran;
                const some = flaky ? ` (${flaky} flaky)` : "";
                const notes = [...leftOut, ...(made ?? [])];
                const said = [`${passed} passed${some}, ${failed} failed.`, ...notes].join("\n");
                return { running: false, flows, total, said, notes, run, plan, guides };
              }
              // A flow's start gives its try; its end keeps the one it had.
              const attempt = e.attempt ?? flows.find((f) => f.file === e.file)?.attempt;
              const one = { file: e.file, status: e.status, ms: e.durationMs, message: e.message, attempt };
              return { running: true, flows: [...flows.filter((f) => f.file !== e.file), one], total, plan, guide };
            });
            if (e.state !== "flow") refreshInfo().catch(fail);
          }
          else {
            const id = nextId.current++;
            if (e.end) {
              setAgentBusy(false);
              setStoppingAgent(false);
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
            setSameSetup(c.sameSetup ?? null);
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
        notifySuccess(`Saved ${p}`);
        await refreshInfo();
      } catch (e) {
        if (!(e instanceof ApiError) || e.version === undefined) return fail(e);
        const there = e.version;
        notifyError(`${e.message}. Nothing was saved.`, [
          { label: "Save mine over it", run: () => void save(there) },
          ...(there === null ? [] : [{ label: "Open the one on the disk", run: () => void open(p) }]),
        ]);
      }
    },
    [client, refreshInfo, fail, open],
  );

  const start = useCallback(async (run = false) => {
    const { path: p, yaml: text } = now.current;
    if (p === null) return false;
    setResults({});
    setLastRun(null);
    setStartingApp(true);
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
    } finally {
      setStartingApp(false);
    }
  }, [client, refreshInfo, fail]);

  /** Takes a step, and shows what came of it. Gives the step as the flow should hold it, if it passed. */
  const take = useCallback(
    async (step: Step | string, show: (r: Omit<StepResult, "text">) => void) => {
      const began = performance.now();
      show({ status: "running" });
      try {
        const r = await client.step(step);
        // A step of the flow's own says what it does already.
        setChooser((open) => (typeof step === "string" ? null : chooserAfter(open, step, r)));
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

  /** Takes a step on the screen, and adds it to the flow if it passes. Says whether it was added. */
  const runAndAdd = useCallback(
    async (step: Step): Promise<boolean> => {
      setBusy(true);
      try {
        const r = await take(step, (x) => {
          if (x.status !== "failed") return;
          const near = x.failure?.nearest?.length ? ` Nearest: ${x.failure.nearest.join("; ")}` : "";
          notifyError(`${writeStep(step)} failed, so it was not added. ${x.failure?.message ?? ""}${near}`);
        });
        // One that opened a file chooser is not the flow's yet: the step with its file is, once a person names it.
        if (r && r.status !== "failed" && !r.instead) {
          record(r.written ?? step, r.status);
          return true;
        }
        return false;
      } catch (e) {
        fail(e);
        return false;
      } finally {
        setBusy(false);
      }
    },
    [take, record, fail],
  );

  /** Takes a step that types a secret: kept by Studio's server under a name, which is all the flow gets. */
  const typeSecret = useCallback(
    async (step: Step, name: string, value: string, onKept: () => void) => {
      const known = name in now.current.vars;
      try {
        if (value !== "") await client.keepSecret(name, value);
      } catch (e) {
        return fail(e);
      }
      await runAndAdd(step);
      if (!known) {
        notifyInfo(
          `The flow has \${${name}}, and Studio keeps its value until it is closed. Other runs, such as \`rehearse test\`, need to be told where to read it.`,
          [{ label: "Set it up in Settings", run: onKept }],
        );
      }
    },
    [client, runAndAdd, fail],
  );

  const add = useCallback(
    (step: Step): boolean => {
      try {
        put(step);
        return true;
      } catch (e) {
        fail(e);
        return false;
      }
    },
    [put, fail],
  );

  const guarded = useCallback(
    (change: () => void) => {
      try {
        change();
      } catch (e) {
        fail(e);
      }
    },
    [fail],
  );

  const removeChosen = useCallback(() => {
    const { chosen: at, yaml: text } = now.current;
    if (!at) return;
    const n = at.to - at.from + 1;
    guarded(() => {
      rearrange(removeSteps(text, at.from, at.to), (i) => (i < at.from ? i : i > at.to ? i - n : null));
      setChosen(null);
    });
  }, [guarded, rearrange]);

  const move = useCallback(
    (from: number, to: number) => {
      const { yaml: text } = now.current;
      if (from === to || to < 0 || to >= stepsOf(text).length) return;
      guarded(() => {
        rearrange(moveStep(text, from, to), (i) =>
          i === from ? to : from < i && i <= to ? i - 1 : to <= i && i < from ? i + 1 : i,
        );
        setChosen({ from: to, to });
      });
    },
    [guarded, rearrange],
  );

  const duplicate = useCallback(
    (index: number) => {
      const { yaml: text } = now.current;
      const step = stepsOf(text)[index];
      if (!step) return;
      guarded(() => {
        rearrange(insertStep(text, index + 1, step.text), (i) => (i <= index ? i : i + 1));
        setChosen({ from: index + 1, to: index + 1 });
      });
    },
    [guarded, rearrange],
  );

  const rewrite = useCallback(
    (index: number, step: Step) => guarded(() => rearrange(replaceStep(now.current.yaml, index, writeStep(step)), (i) => i)),
    [guarded, rearrange],
  );

  /** The step being pointed takes this selector, its own arguments kept; or its pictures cover what it finds. */
  const pointAt = useCallback(
    async (selector: { [key: string]: Json }) => {
      const { step: index, cover } = pointing ?? { step: -1 };
      setPointing(null);
      const step = stepsOf(now.current.yaml)[index];
      if (!step) return;
      try {
        if (cover) {
          const { show } = await client.readStep(step.text);
          const was = typeof show === "object" && show !== null && !Array.isArray(show) ? show.blur : undefined;
          const blur = [...(Array.isArray(was) ? was : was === undefined || was === null ? [] : [was]), selector];
          const text = setUnder(step.text, "show", "blur", blur, true);
          return guarded(() => rearrange(replaceStep(now.current.yaml, index, text), (i) => i));
        }
        rewrite(index, withSelector(await client.readStep(step.text), selector, words?.selectorKeys ?? []));
      } catch (e) {
        fail(e);
      }
    },
    [client, pointing, words, rewrite, guarded, rearrange, fail],
  );

  /** Puts the steps chosen in a file of their own, with a `flow:` step calling it in their place. */
  const share = useCallback(
    async (name: string, file: string) => {
      const { chosen: at, yaml: text } = now.current;
      if (!at) return;
      try {
        const taken = stepsOf(text).slice(at.from, at.to + 1);
        await client.saveFlow(file, stepsFile(name, taken.map((s) => s.text)), null);
        const without = removeSteps(text, at.from, at.to);
        const n = at.to - at.from;
        rearrange(insertStep(without, at.from, writeStep({ flow: file })), (i) =>
          i < at.from ? i : i > at.to ? i - n : null,
        );
        setChosen({ from: at.from, to: at.from });
        await refreshInfo();
        notifyInfo(`Those steps are in ${file} now. Save this flow to keep the step that calls them.`);
      } catch (e) {
        fail(e);
      }
    },
    [client, rearrange, refreshInfo, fail],
  );

  /** Runs the last run again when a file it uses is saved, or stops doing so. */
  const setRunAgain = useCallback(
    async (on: boolean) => {
      try {
        await client.runAgain(on);
        await refreshInfo();
      } catch (e) {
        fail(e);
      }
    },
    [client, refreshInfo, fail],
  );

  const runFlows = useCallback(
    async (paths: string[], choices?: RunChoices) => {
      setBatch({ running: true, flows: [], total: paths.length, guide: choices?.guide !== undefined });
      try {
        await client.runFlows(paths, choices);
      } catch (e) {
        setBatch(null);
        fail(e);
      }
    },
    [client, fail],
  );

  const runPlan = useCallback(
    async (name: string, choices?: RunChoices) => {
      const total = info?.plans?.find((p) => p.name === name)?.flows.length;
      setBatch({ running: true, flows: [], total, plan: name, guide: choices?.guide !== undefined });
      try {
        await client.runPlan(name, choices);
      } catch (e) {
        setBatch(null);
        fail(e);
      }
    },
    [client, fail, info?.plans],
  );

  const rename = useCallback(
    async (to: string) => {
      const { path: from } = now.current;
      if (from === null) return;
      try {
        await client.renameFlow(from, to);
        setPath(to);
        await refreshInfo();
        notifySuccess(`Renamed to ${to}`);
      } catch (e) {
        fail(e);
      }
    },
    [client, refreshInfo, fail],
  );

  /** Deletes the open flow's file, and opens another. */
  const remove = useCallback(async () => {
    const { path: at, saved: known } = now.current;
    if (at === null) return;
    try {
      if (known.version !== null) await client.deleteFlow(at, known.version);
      const next = (await refreshInfo()).flows[0];
      setPath(null);
      notifySuccess(`Deleted ${at}`);
      if (next) await open(next);
    } catch (e) {
      fail(e);
    }
  }, [client, refreshInfo, open, fail]);

  /** A new file holding what the open one does now, saved or not. */
  const copyTo = useCallback((file: string) => {
    setPath(file);
    setSaved({ yaml: "", version: null });
    notifyInfo(`Duplicated to ${file} — save to write it to disk`);
  }, []);

  const runStep = useCallback(
    async (index: number): Promise<{ ok: boolean; ms?: number; message?: string }> => {
      const s = stepsOf(now.current.yaml)[index];
      if (!s) return { ok: false };
      const of = starts.current;
      let lastMs: number | undefined;
      let lastMessage: string | undefined;
      const r = await take(s.text, (x) => {
        if (x.ms !== undefined) lastMs = x.ms;
        if (x.failure?.message) lastMessage = x.failure.message;
        if (starts.current === of) setResults((all) => ({ ...all, [index]: { ...x, text: s.text } }));
      });
      return {
        ok: starts.current === of && r !== null && r.status !== "failed",
        ms: lastMs,
        message: r?.failure?.message ?? lastMessage,
      };
    },
    [take],
  );

  const runOne = useCallback(
    async (index: number) => {
      setBusy(true);
      setStoppingRun(false);
      stopRun.current = false;
      try {
        const res = await runStep(index);
        if (stopRun.current) {
          notifyInfo(`Step ${index + 1} stopped`);
        } else if (res.ok) {
          notifySuccess(`Step ${index + 1} passed${res.ms !== undefined ? ` (${res.ms} ms)` : ""}`);
        } else {
          notifyError(`Step ${index + 1} failed${res.message ? `: ${res.message}` : ""}`);
        }
      } finally {
        setStoppingRun(false);
        setBusy(false);
      }
    },
    [runStep],
  );

  /** From a fresh start, the steps up to this one, stopping at the first that fails. */
  const runTo = useCallback(
    async (last: number) => {
      setBusy(true);
      setStoppingRun(false);
      setLastRun(null);
      stopRun.current = false;
      const began = performance.now();
      const total = last + 1;
      const fullFlow = total >= stepsOf(now.current.yaml).length;
      setRunTotal(total);
      try {
        if (!(await start(true))) {
          const ms = Math.round(performance.now() - began);
          if (stopRun.current) {
            setLastRun({ status: "stopped", passed: 0, total, ms });
            notifyInfo("Run stopped");
          } else {
            setLastRun({ status: "failed", passed: 0, total, message: "App failed to start", ms });
            notifyError("App failed to start");
          }
          return;
        }
        let passed = 0;
        let failedStep: number | undefined;
        let failedMessage: string | undefined;
        for (let i = 0; i <= last && !stopRun.current; i++) {
          const res = await runStep(i);
          if (res.ok) {
            passed++;
          } else {
            failedStep = i;
            failedMessage = res.message;
            break;
          }
        }
        const ms = Math.round(performance.now() - began);
        const secs = (ms / 1000).toFixed(1);
        if (stopRun.current) {
          setLastRun({ status: "stopped", passed, total, ms });
          notifyInfo(`Run stopped after ${passed}/${total} steps`);
        } else if (failedStep !== undefined) {
          setLastRun({ status: "failed", passed, total, failedStep, message: failedMessage, ms });
          notifyError(`Failed at step ${failedStep + 1}/${total}${failedMessage ? `: ${failedMessage}` : ""}`);
        } else {
          setLastRun({ status: "passed", passed, total, ms });
          notifySuccess(
            fullFlow
              ? `Flow passed · ${total} ${total === 1 ? "step" : "steps"} in ${secs}s`
              : `Steps 1–${total} passed in ${secs}s`,
          );
        }
      } finally {
        setRunTotal(null);
        setStoppingRun(false);
        setBusy(false);
      }
    },
    [start, runStep],
  );

  /** The app starts in another environment from now on: at once, if it was running or had failed to. */
  const switchTo = useCallback(
    async (name: string) => {
      stopRun.current = true;
      void client.stopStep().catch(() => {});
      try {
        const before = (await refreshInfo()).session.state;
        await client.chooseEnvironment(name);
        await refreshInfo();
        notifyInfo(`Switched environment to ${name}`);
        if (before !== "none" && before !== "ended") await start();
      } catch (e) {
        fail(e);
      }
    },
    [client, refreshInfo, start, fail],
  );

  const createFlow = useCallback(
    async (name: string, file: string) => {
      // Its apps come from a flow: the open file may be steps alone, which have none.
      let from = now.current.yaml;
      const other = info?.flows[0];
      if (!hasKey(from, "app") && !hasKey(from, "apps") && other) from = (await client.readFlow(other)).yaml;
      setPath(file);
      edit(newFlow(from, name));
      setChosen(null);
      setSaved({ yaml: "", version: null });
      setResults({});
      setLastRun(null);
    },
    [client, info, edit],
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
    /** What Check all found; null until it is first used. */
    found,
    checkAll,
    /** Whether the last run starts again when a file it uses is saved. */
    runAgain: info?.runAgain ?? false,
    setRunAgain: (on: boolean) => void setRunAgain(on),
    goTo,
    goToLine,
    session,
    running,
    words,
    online,
    path,
    yaml,
    edit,
    dirty,
    steps,
    problems,
    leftOut,
    sameSetup,
    results,
    lastRun,
    runTotal,
    dismissLastRun: () => setLastRun(null),
    environments: info?.environments ?? { all: [], chosen: null },
    plans: info?.plans ?? [],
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
    looking,
    look: () => {
      setLooking(true);
      void look(undefined, true)
        .catch(fail)
        .finally(() => setLooking(false));
    },
    vars,
    log,
    starting: startingApp || session.state === "starting",
    stoppingRun,
    stoppingBatch,
    stoppingSession,
    stoppingAgent,
    /** Nothing else may touch the app now. */
    busy: busy || startingApp || stoppingSession || agentBusy || session.state === "starting" || (info?.running ?? false),
    runInProgress: busy,
    stopRun: () => {
      stopRun.current = true;
      setStoppingRun(true);
      void client.stopStep().catch(() => {});
    },
    open,
    refreshInfo: () => void refreshInfo().catch(fail),
    save: () => void save(),
    start: () => void start(),
    stopSession: () => {
      setStoppingSession(true);
      void client
        .stopSession()
        .then(() => notifyInfo("App stopped"), fail)
        .finally(() => setStoppingSession(false));
    },
    typeSecret: (s: Step, name: string, value: string, onKept: () => void) => void typeSecret(s, name, value, onKept),
    /** Resolves to whether the step passed and was added. */
    runAndAdd: (s: Step) => runAndAdd(s),
    chooser,
    leaveChooser: () => setChooser(null),
    add,
    runOne: (i: number) => void runOne(i),
    runTo: (i: number) => void runTo(i),
    createFlow: (name: string, file: string) => void createFlow(name, file).catch(fail),
    /** The open file holds steps that flows call, and has no app of its own to start. */
    isShared: path !== null && hasKey(yaml, "steps") && !hasKey(yaml, "app") && !hasKey(yaml, "apps"),
    shared: info?.shared ?? [],
    chosen,
    choose: setChosen,
    removeChosen,
    move,
    duplicate,
    rewrite,
    pointing,
    setPointing,
    pointAt: (s: { [key: string]: Json }) => void pointAt(s),
    share: (name: string, file: string) => void share(name, file),
    batch,
    dismissBatch: () => setBatch(null),
    drawing,
    dismissDrawing: () => setDrawing(null),
    /** One that was being drawn before this page was opened. */
    noteDrawing: (guide: string) => setDrawing((d) => d ?? { guide, running: true, lines: [] }),
    runFlows: (paths: string[], choices?: RunChoices) => void runFlows(paths, choices),
    runPlan: (name: string, choices?: RunChoices) => void runPlan(name, choices),
    /** Reports an error via toast. */
    fail,
    stopFlows: () => {
      stoppingBatchRef.current = true;
      setStoppingBatch(true);
      notifyInfo("Stopping flows…");
      void client.stopFlows().catch((e) => {
        stoppingBatchRef.current = false;
        setStoppingBatch(false);
        fail(e);
      });
    },
    rename: (to: string) => void rename(to),
    remove: () => void remove(),
    copyTo,
    messages,
    thinking,
    agentBusy,
    ask: (t: string) => void ask(t),
    setGoal: (t: string) => void setGoal(t),
    stopAgent: () => {
      setStoppingAgent(true);
      notifyInfo("Stopping agent…");
      void client.stopAgent().catch((e) => {
        setStoppingAgent(false);
        fail(e);
      });
    },
  };
}

export type { FittingStep };
