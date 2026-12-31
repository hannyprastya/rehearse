/**
 * The finished video guides, and the look being chosen for one: the texts it is written in, as they
 * would be saved, and the guide as it looks with them. Kept apart from the view, so leaving it loses nothing.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, type StudioClient } from "./api/client";
import type { FinishedGuide, Json, Looked, Says } from "./api/types";
import { replaceStep, setUnder, stepsOf } from "./flow/yaml";
import type { Drawing, Scope } from "./lib/look";
import { notifyError, notifySuccess } from "./lib/notify";

export type GuidesEdit = ReturnType<typeof useGuides>;

/** A file as it was read or saved last, and its text now. */
interface Doc {
  path: string;
  saved: string;
  text: string;
  version: string | null;
}

interface Docs {
  guide: string;
  /** Which reading this is: the guide's pictures may be others by the next. */
  read: number;
  flow: Doc;
  workspace: Doc;
}

/** What the texts say: known at once for a change made here, before the server has read it. */
interface Said {
  own: Says;
  ours: Says;
  /** By the flow's step, from 1. */
  shows: Record<number, Says>;
}

const NOTHING: Said = { own: {}, ours: {}, shows: {} };
const isDirty = (d: Doc) => d.text !== d.saved;
const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

function put(says: Says, name: string, value: Json | undefined): Says {
  const { [name]: _, ...rest } = says;
  return value === undefined ? rest : { ...rest, [name]: value };
}

/** `unsaved`: the files changed in another part of Studio and not saved there, which a save here would be over. */
export function useGuides(client: StudioClient, active: boolean, drawing: Drawing | null, onDrawing: (guide: string) => void, unsaved: string[]) {
  const [all, setAll] = useState<FinishedGuide[] | null>(null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [docs, setDocs] = useState<Docs | null>(null);
  const [looked, setLooked] = useState<(Looked & { guide: string }) | null>(null);
  const [said, setSaid] = useState<Said>(NOTHING);
  /** Why it can't be shown, or can't look as asked. */
  const [problem, setProblem] = useState<string | null>(null);
  const [scope, setScope] = useState<Scope>("flow");
  const [saving, setSaving] = useState(false);
  const now = useRef({ docs });
  now.current.docs = docs;
  const reads = useRef(0);
  /** Whether what is asked for now can be drawn, once the server has said so. */
  const checking = useRef<Promise<boolean>>(Promise.resolve(true));
  const noted = useRef(onDrawing);
  noted.current = onDrawing;
  const dirty = docs !== null && (isDirty(docs.flow) || isDirty(docs.workspace));

  // Again once one is drawn: it has a video now.
  const settledDrawing = drawing?.running ? null : drawing;
  useEffect(() => {
    if (!active) return;
    let current = true;
    client.guides().then(
      ({ guides, drawing: going }) => {
        if (!current) return;
        if (going !== null) noted.current(going);
        setAll(guides);
        setChosen((was) => (was && guides.some((g) => g.path === was) ? was : (guides[0]?.path ?? null)));
      },
      (e: unknown) => current && setProblem(why(e)),
    );
    return () => {
      current = false;
    };
  }, [client, active, settledDrawing]);

  const read = useCallback(
    async (guide: string, file: string) => {
      const read = ++reads.current;
      const [flow, ws] = await Promise.all([client.readFlow(file), client.workspace()]);
      if (read !== reads.current) return;
      setDocs({
        guide,
        read,
        flow: { path: file, saved: flow.yaml, text: flow.yaml, version: flow.version },
        workspace: { path: ws.path, saved: ws.yaml ?? "", text: ws.yaml ?? "", version: ws.version },
      });
    },
    [client],
  );

  const file = all?.find((g) => g.path === chosen)?.file ?? null;
  // What is on the disk now, unless there are changes here to keep.
  useEffect(() => {
    if (!active || chosen === null || file === null) return;
    const d = now.current.docs;
    if (d?.guide === chosen && (isDirty(d.flow) || isDirty(d.workspace))) return;
    setProblem(null);
    read(chosen, file).catch((e: unknown) => {
      setDocs(null);
      setLooked(null);
      setProblem(why(e));
    });
  }, [active, chosen, file, read]);

  const [guide, reading, flowText, workspaceText] = [docs?.guide, docs?.read, docs?.flow.text, docs?.workspace.text];
  useEffect(() => {
    if (guide === undefined || flowText === undefined || workspaceText === undefined) return;
    let current = true;
    let answer = (_: boolean) => {};
    checking.current = new Promise((done) => (answer = done));
    // A colour being picked changes many times a second.
    const t = window.setTimeout(() => {
      client.lookAt(guide, flowText, workspaceText).then(
        (l) => {
          if (!current) return;
          answer(true);
          setLooked({ ...l, guide });
          setSaid({ own: l.own, ours: l.ours, shows: Object.fromEntries(l.steps.flatMap((s) => (s.step ? [[s.step, s.show]] : []))) });
          setProblem(null);
        },
        (e: unknown) => {
          if (!current) return;
          answer(false);
          setProblem(why(e));
        },
      );
    }, 120);
    return () => {
      current = false;
      answer(false);
      window.clearTimeout(t);
    };
  }, [client, guide, reading, flowText, workspaceText]);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const change = useCallback((which: "flow" | "workspace", edit: (text: string) => string, says: (s: Said) => Said) => {
    const d = now.current.docs;
    if (!d) return;
    try {
      const text = edit(d[which].text);
      const next = { ...d, [which]: { ...d[which], text } };
      now.current.docs = next;
      setDocs(next);
      setSaid(says);
    } catch (e) {
      notifyError(why(e));
    }
  }, []);

  /** Sets one of `guide:`'s settings where the scope says, or takes it out. */
  const set = useCallback(
    (name: string, value: Json | undefined) =>
      change(
        scope,
        (text) => setUnder(text, "guide", name, value),
        (s) => (scope === "flow" ? { ...s, own: put(s.own, name, value) } : { ...s, ours: put(s.ours, name, value) }),
      ),
    [change, scope],
  );

  /** Sets one key of a step's `show:`, or takes it out. The step is the flow's, from 1. */
  const show = useCallback(
    (step: number, name: string, value: Json | undefined) =>
      change(
        "flow",
        (text) => {
          const at = stepsOf(text)[step - 1];
          if (!at) throw new Error("That step is gone from the flow.");
          return replaceStep(text, step - 1, setUnder(at.text, "show", name, value, true));
        },
        (s) => ({ ...s, shows: { ...s.shows, [step]: put(s.shows[step] ?? {}, name, value) } }),
      ),
    [change],
  );

  const undo = useCallback(() => {
    const back = (d: Doc) => ({ ...d, text: d.saved });
    setDocs((d) => d && { ...d, flow: back(d.flow), workspace: back(d.workspace) });
  }, []);

  /** Saves what was changed; answers whether all of it is on the disk. */
  const save = useCallback(async (): Promise<boolean> => {
    setSaving(true);
    try {
      // One changed a moment ago, by leaving a field for the button, is still being looked at.
      for (let last: Promise<boolean> | null = null; last !== checking.current; ) {
        last = checking.current;
        if (!(await last) && last === checking.current) return false;
      }
    } finally {
      setSaving(false);
    }
    const d = now.current.docs;
    if (!d) return false;
    setSaving(true);
    try {
      for (const which of ["flow", "workspace"] as const) {
        const doc = d[which];
        if (!isDirty(doc)) continue;
        const version =
          which === "flow"
            ? await client.saveFlow(doc.path, doc.text, doc.version)
            : await client.saveWorkspace(doc.path, doc.text, doc.version);
        setDocs((all) => all && { ...all, [which]: { ...all[which], saved: doc.text, version } });
        notifySuccess(`Saved ${doc.path}`);
      }
      return true;
    } catch (e) {
      const changed = e instanceof ApiError && e.version !== undefined;
      notifyError(
        changed ? `${why(e)}. Nothing was saved over it.` : why(e),
        changed ? [{ label: "Start from the one on the disk", run: () => void read(d.guide, d.flow.path).catch((x) => notifyError(why(x))) }] : undefined,
      );
      return false;
    } finally {
      setSaving(false);
    }
  }, [client, read]);

  const draw = useCallback(async () => {
    const at = now.current.docs?.guide;
    if (at === undefined || !(await save())) return;
    await client.drawGuide(at).catch((e: unknown) => notifyError(why(e)));
  }, [client, save]);

  const changed = docs ? [docs.flow, docs.workspace].filter(isDirty).map((d) => d.path) : [];
  const held = unsaved.filter((f) => f === file || changed.includes(f));
  /** What is asked for can be drawn, and saving it is over nothing. */
  const ready = looked?.guide === chosen && looked !== null && problem === null && held.length === 0 && !saving;
  return {
    all,
    chosen,
    choose: setChosen,
    /** The one chosen, once it is read. */
    guide: all?.find((g) => g.path === chosen) ?? null,
    looked: looked?.guide === chosen ? looked : null,
    said,
    problem,
    scope,
    setScope,
    set,
    show,
    dirty,
    /** The files that have changes not saved. */
    changed,
    /** Of these, what is changed elsewhere in Studio and not saved. */
    held,
    ready,
    undo,
    save: () => void (ready && dirty && save()),
    draw: () => void draw(),
    stop: () => void client.stopDrawing().catch((e: unknown) => notifyError(why(e))),
  };
}
