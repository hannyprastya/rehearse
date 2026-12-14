/**
 * The files the workspace is written in, as they are being edited: its own, and
 * its environments'. Kept apart from the view, so leaving it loses nothing.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, type StudioClient } from "./api/client";
import type { Problem, WorkspaceFile } from "./api/types";
import { addEnvironment, addSecret } from "./flow/yaml";
import type { Notice } from "./useStudio";

export type WorkspaceEdit = ReturnType<typeof useWorkspace>;

/** A file as it was read or saved last, and its text now. */
interface Doc {
  saved: string | null;
  version: string | null;
  text: string;
  settings: WorkspaceFile["settings"];
}

const isDirty = (d: Doc | undefined) => d !== undefined && d.text !== (d.saved ?? "");

/** What a new environment's own file starts as, with none to start from. */
const START = "vars:\n  site: https://example.com\n";

export function useWorkspace(client: StudioClient, onSaved: () => void) {
  const [files, setFiles] = useState<string[]>([]);
  const [file, setFile] = useState<string | null>(null);
  const [docs, setDocs] = useState<Record<string, Doc>>({});
  const [problems, setProblems] = useState<Problem[]>([]);
  const [notice, setNotice] = useState<Notice | null>(null);
  /** Something was saved while Studio has been open, so what runs may go by what was before. */
  const [changed, setChanged] = useState(false);
  const now = useRef({ file, docs });
  now.current = { file, docs };

  const doc = file === null ? undefined : docs[file];
  const text = doc?.text ?? "";

  const fail = (e: unknown) => setNotice({ kind: "error", text: e instanceof Error ? e.message : String(e) });

  const read = useCallback(
    async (name?: string) => {
      const f = await client.workspace(name);
      // One being made here is not on the disk yet, so the server doesn't list it.
      const made = Object.entries(now.current.docs).filter(([n, d]) => d.version === null && !f.files.includes(n));
      setFiles([...f.files, ...made.map(([n]) => n)]);
      setDocs((all) => ({
        ...all,
        [f.path]: { saved: f.yaml, version: f.version, text: f.yaml ?? "", settings: f.settings },
      }));
      return f;
    },
    [client],
  );

  const open = useCallback(
    async (name?: string) => {
      setNotice(null);
      try {
        // What is on the disk now, unless there are changes here to keep.
        if (name !== undefined && isDirty(now.current.docs[name])) return setFile(name);
        const { path } = await read(name);
        // With none named, only for want of one: another may have been opened meanwhile.
        setFile((at) => (name === undefined ? (at ?? path) : path));
      } catch (e) {
        fail(e);
      }
    },
    [read],
  );

  const refresh = useCallback(() => void open(now.current.file ?? undefined), [open]);

  useEffect(() => {
    if (file === null || (doc?.saved === null && text === "")) return setProblems([]);
    let current = true;
    const t = window.setTimeout(
      () => client.checkWorkspace(file, text).then((p) => current && setProblems(p), () => {}),
      250,
    );
    return () => {
      current = false;
      window.clearTimeout(t);
    };
  }, [client, file, doc?.saved, text]);

  const dirty = Object.values(docs).some(isDirty);
  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const setText = useCallback((t: string) => {
    const at = now.current.file;
    if (at !== null) setDocs((all) => (all[at] ? { ...all, [at]: { ...all[at], text: t } } : all));
  }, []);

  const save = useCallback(
    async (over?: string | null) => {
      const { file: name, docs: all } = now.current;
      const d = name === null ? undefined : all[name];
      if (name === null || !d) return;
      try {
        const version = await client.saveWorkspace(name, d.text, over === undefined ? d.version : over);
        setDocs((a) => ({ ...a, [name]: { ...a[name], saved: d.text, version } }));
        setNotice(null);
        setChanged(true);
        onSaved();
      } catch (e) {
        if (!(e instanceof ApiError) || e.version === undefined) return fail(e);
        const there = e.version;
        setNotice({
          kind: "error",
          text: `${e.message}. Nothing was saved.`,
          actions: [
            { label: "Save mine over it", run: () => void save(there) },
            { label: "Open the one on the disk", run: () => void read(name).catch(fail) },
          ],
        });
      }
    },
    [client, read, onSaved],
  );

  /** Writes a new environment, from one there is when there is one, for the person to change and save. */
  const add = useCallback(
    async (name: string, own: boolean) => {
      try {
        const main = now.current.docs[files[0]] ? files[0] : (await read()).path;
        const others = (await client.workspace()).files.slice(1);
        if (!own) {
          const at = now.current.docs[main];
          const text = addEnvironment(isDirty(at) ? at.text : ((await read(main)).yaml ?? ""), name);
          setDocs((all) => ({ ...all, [main]: { ...all[main], text } }));
          return setFile(main);
        }
        const made = `${main.replace(/\.ya?ml$/, "")}.${name}.yaml`;
        const like = others.length > 0 ? await client.workspace(others[0]) : null;
        const settings = like?.settings ?? ["vars", "tags", "agents"].map((s) => ({ name: s, detail: null }));
        setDocs((all) => ({
          ...all,
          [made]: { saved: null, version: null, text: like?.yaml || START, settings },
        }));
        setFiles((all) => (all.includes(made) ? all : [...all, made]));
        setFile(made);
      } catch (e) {
        fail(e);
      }
    },
    [client, files, read],
  );

  /** Writes where a secret is read from, for the person to look at and save. */
  const secret = useCallback(
    async (name: string) => {
      try {
        const main = now.current.docs[files[0]] ? files[0] : (await read()).path;
        const at = now.current.docs[main];
        const text = addSecret(isDirty(at) ? at.text : ((await read(main)).yaml ?? ""), name);
        setDocs((all) => ({ ...all, [main]: { ...all[main], text } }));
        setFile(main);
        const variable = text.match(new RegExp(`\\b${name}: "\\$\\{env\\.(\\w+)\\}"`))?.[1] ?? name.toUpperCase();
        setNotice({ kind: "info", text: `Save this, then put ${variable}=… in a .env file beside rehearse.yaml, kept out of git, or set it in the terminal where you run \`rehearse\`.` });
      } catch (e) {
        fail(e);
      }
    },
    [files, read],
  );

  return {
    files,
    file,
    settings: doc?.settings ?? [],
    /** Not on the disk yet. */
    fresh: doc?.saved === null,
    text,
    setText,
    problems,
    notice,
    dismiss: () => setNotice(null),
    dirty,
    dirtyFiles: Object.keys(docs).filter((n) => isDirty(docs[n])),
    canSave: isDirty(doc) && problems.length === 0,
    changed,
    settled: () => setChanged(false),
    refresh,
    open: (n: string) => void open(n),
    add: (n: string, own: boolean) => void add(n, own),
    secret: (name: string) => void secret(name),
    save: () => void save(),
  };
}
