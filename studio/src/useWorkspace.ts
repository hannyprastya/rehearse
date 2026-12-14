/** The workspace's file as it is being edited. Kept apart from the view, so leaving it loses nothing. */
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, type StudioClient } from "./api/client";
import type { Problem, WorkspaceFile } from "./api/types";
import type { Notice } from "./useStudio";

export type WorkspaceEdit = ReturnType<typeof useWorkspace>;

export function useWorkspace(client: StudioClient, onSaved: () => void) {
  const [file, setFile] = useState<WorkspaceFile | null>(null);
  const [text, setText] = useState("");
  const [problems, setProblems] = useState<Problem[]>([]);
  const [notice, setNotice] = useState<Notice | null>(null);
  /** It was saved while Studio has been open, so what runs may go by the one before. */
  const [changed, setChanged] = useState(false);
  const dirty = file !== null && text !== (file.yaml ?? "");
  const now = useRef({ file, text, dirty });
  now.current = { file, text, dirty };

  const fail = (e: unknown) => setNotice({ kind: "error", text: e instanceof Error ? e.message : String(e) });

  const load = useCallback(async () => {
    try {
      const f = await client.workspace();
      setFile(f);
      setText(f.yaml ?? "");
      setNotice(null);
    } catch (e) {
      fail(e);
    }
  }, [client]);

  /** As the view opens: what is on the disk now, unless there are changes here to keep. */
  const refresh = useCallback(() => {
    if (!now.current.dirty) void load();
  }, [load]);

  useEffect(() => {
    if (file === null || (file.yaml === null && text === "")) return setProblems([]);
    const t = window.setTimeout(() => client.checkWorkspace(text).then(setProblems, () => {}), 250);
    return () => window.clearTimeout(t);
  }, [client, file, text]);

  useEffect(() => {
    if (!dirty) return;
    const warn = (e: BeforeUnloadEvent) => e.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [dirty]);

  const save = useCallback(
    async (over?: string | null) => {
      const { file: f, text: written } = now.current;
      if (!f) return;
      try {
        const version = await client.saveWorkspace(written, over === undefined ? f.version : over);
        setFile({ ...f, yaml: written, version });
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
            { label: "Open the one on the disk", run: () => void load() },
          ],
        });
      }
    },
    [client, load, onSaved],
  );

  return {
    file,
    text,
    setText,
    problems,
    notice,
    dismiss: () => setNotice(null),
    dirty,
    changed,
    settled: () => setChanged(false),
    refresh,
    save: () => void save(),
  };
}
