/** The YAML editor: a flow's, and the workspace file's. */
import { useEffect, useRef } from "react";
import { autocompletion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab, redo, undo } from "@codemirror/commands";
import { yaml as yamlLang } from "@codemirror/lang-yaml";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, highlightActiveLine, keymap, lineNumbers } from "@codemirror/view";
import { tags } from "@lezer/highlight";

function colors(dark: boolean) {
  return syntaxHighlighting(
    HighlightStyle.define([
      { tag: tags.definition(tags.propertyName), color: dark ? "#93c5fd" : "#1d4ed8" },
      { tag: tags.string, color: dark ? "#86efac" : "#15803d" },
      { tag: tags.comment, color: dark ? "#71717a" : "#71717a", fontStyle: "italic" },
    ]),
  );
}

/** The page's nonce: the styles the editor makes as it runs are let in by it. */
const NONCE = document.querySelector<HTMLMetaElement>('meta[name="rehearse-nonce"]')?.content ?? "";

function makeEditorTheme(dark: boolean) {
  return EditorView.theme(
    {
      "&": {
        color: dark ? "#f4f4f5" : "#18181b",
        backgroundColor: dark ? "#18181b" : "#ffffff",
      },
      ".cm-content": {
        caretColor: dark ? "#f4f4f5" : "#18181b",
        padding: "10px 0",
      },
      ".cm-gutters": {
        backgroundColor: dark ? "#141417" : "#fafafa",
        borderRight: dark ? "1px solid rgba(255,255,255,0.08)" : "1px solid #e4e4e7",
        color: dark ? "#71717a" : "#a1a1aa",
      },
      ".cm-activeLine": {
        backgroundColor: dark ? "rgba(255,255,255,0.035)" : "rgba(0,0,0,0.025)",
      },
      "&.cm-focused .cm-selectionBackground, .cm-selectionBackground": {
        backgroundColor: dark ? "rgba(99,102,241,0.28)" : "rgba(99,102,241,0.14)",
      },
      ".cm-tooltip": {
        backgroundColor: dark ? "#27272a" : "#ffffff",
        border: dark ? "1px solid rgba(255,255,255,0.12)" : "1px solid #e4e4e7",
        borderRadius: "8px",
        color: dark ? "#f4f4f5" : "#18181b",
        boxShadow: "0 10px 25px rgba(0,0,0,0.12)",
      },
      ".cm-tooltip-autocomplete > ul > li[aria-selected]": {
        backgroundColor: dark ? "#3f3f46" : "#f4f4f5",
        color: dark ? "#ffffff" : "#09090b",
      },
    },
    { dark }
  );
}

interface Props {
  text: string;
  dark: boolean;
  /** What is wrong, and on which line, from 1. */
  problems: Array<{ line: number; message: string }>;
  /** A line to put the cursor on, each time this is another object. */
  goTo?: { line: number } | null;
  complete: (ctx: CompletionContext) => CompletionResult | null;
  onChange: (text: string) => void;
  onSave: () => void;
}

/** Another file is another editor: give it a `key`, so that undo never brings back the last one's text. */
export function YamlEditor(props: Props) {
  const { text, dark, problems } = props;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const themeRef = useRef(new Compartment());
  // The editor is made once, and reads what is true now from here.
  const now = useRef(props);
  now.current = props;

  useEffect(() => {
    if (!hostRef.current) return;
    const state = EditorState.create({
      doc: now.current.text,
      extensions: [
        lineNumbers(),
        highlightActiveLine(),
        history(),
        yamlLang(),
        themeRef.current.of([makeEditorTheme(dark), colors(dark)]),
        autocompletion({ override: [(ctx) => now.current.complete(ctx)] }),
        lintGutter(),
        EditorView.cspNonce.of(NONCE),
        keymap.of([
          ...defaultKeymap,
          ...historyKeymap,
          // With Control too on a Mac, where the keymap above has only Command.
          { key: "Ctrl-z", run: undo, shift: redo },
          { key: "Ctrl-y", run: redo },
          indentWithTab,
          {
            key: "Mod-s",
            run: () => {
              now.current.onSave();
              return true;
            },
          },
        ]),
        EditorView.updateListener.of((u) => {
          if (!u.docChanged) return;
          const changed = u.state.doc.toString();
          if (changed !== now.current.text) now.current.onChange(changed);
        }),
      ],
    });

    const view = new EditorView({ state, parent: hostRef.current });
    viewRef.current = view;
    return () => {
      view.destroy();
      viewRef.current = null;
    };
  }, []);

  // A step added by a click leaves the cursor out of the editor, and is undone all the same.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const view = viewRef.current;
      if (!view || e.defaultPrevented || e.altKey || !(e.metaKey || e.ctrlKey)) return;
      const at = e.target instanceof HTMLElement ? e.target : null;
      // A field has its own undo, and a dialog is about something else.
      if (at?.closest("input, textarea, select, [contenteditable], dialog") || document.querySelector("dialog[open]")) return;
      const k = e.key.toLowerCase();
      const run = k === "z" ? (e.shiftKey ? redo : undo) : k === "y" && e.ctrlKey ? redo : null;
      if (!run) return;
      e.preventDefault();
      run(view);
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({ effects: themeRef.current.reconfigure([makeEditorTheme(dark), colors(dark)]) });
  }, [dark]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const doc = view.state.doc.toString();
    if (doc !== text) {
      // Only what differs, so the cursor and the rest of the text stay where they are.
      let from = 0;
      const least = Math.min(doc.length, text.length);
      while (from < least && doc[from] === text[from]) from++;
      let end = 0;
      while (end < least - from && doc[doc.length - 1 - end] === text[text.length - 1 - end]) end++;
      view.dispatch({
        changes: { from, to: doc.length - end, insert: text.slice(from, text.length - end) },
        effects: EditorView.scrollIntoView(from),
      });
    }
  }, [text]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const doc = view.state.doc;
    const found: Diagnostic[] = problems.map((p) => {
      const at = doc.line(Math.min(Math.max(p.line, 1), doc.lines));
      return { from: at.from, to: at.to, severity: "error", message: p.message };
    });
    view.dispatch(setDiagnostics(view.state, found));
    // Placed anew when the problems change; CodeMirror moves them with the text meanwhile.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [problems]);

  const { goTo } = props;
  useEffect(() => {
    const view = viewRef.current;
    if (!view || !goTo) return;
    const at = view.state.doc.line(Math.min(goTo.line, view.state.doc.lines));
    view.dispatch({ selection: { anchor: at.to }, effects: EditorView.scrollIntoView(at.from, { y: "center" }) });
    view.focus();
  }, [goTo]);

  return <div className="cm-host min-h-0 flex-1 overflow-hidden" ref={hostRef} />;
}
