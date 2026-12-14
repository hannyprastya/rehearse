import { useEffect, useRef } from "react";
import {
  autocompletion,
  snippetCompletion,
  type Completion,
  type CompletionContext,
} from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { yaml as yamlLang } from "@codemirror/lang-yaml";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, highlightActiveLine, keymap, lineNumbers } from "@codemirror/view";
import { tags } from "@lezer/highlight";
import { FileCode2, PanelBottomClose, Play, SkipForward } from "lucide-react";
import { scalar } from "../flow/yaml";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";

/** What a verb's value looks like, for those most often typed by hand. */
const SHAPES: Record<string, string> = {
  tap: "tap: { id: ${} }",
  doubleTap: "doubleTap: { id: ${} }",
  longPress: "longPress: { id: ${} }",
  setText: 'setText: { id: ${}, to: "${}" }',
  type: 'type: "${}"',
  key: "key: ${enter}",
  see: "see: { text: ${} }",
  notSee: "notSee: { text: ${} }",
  read: "read: { id: ${}, as: ${value} }",
  scroll: "scroll: { until: { text: ${} } }",
  swipe: "swipe: ${left}",
  wait: "wait: ${1s}",
  network: "network: ${offline}",
};

/**
 * Whether an app's own words may be offered as they are: a flow runs `${…}`, and
 * reads `/…/` as a pattern. The core keeps the same from the selectors it writes.
 */
const plain = (s: string) => !s.includes("${") && !(s.length >= 2 && s.startsWith("/") && s.endsWith("/"));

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
  studio: Studio;
  dark: boolean;
  onCollapse?: () => void;
}

export function FlowEditor({ studio, dark, onCollapse }: Props) {
  const { yaml, steps, problems, results } = studio;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const themeRef = useRef(new Compartment());
  // The editor is made once, and reads what is true now from here.
  const now = useRef(studio);
  now.current = studio;

  useEffect(() => {
    if (!hostRef.current) return;

    function completionSource(ctx: CompletionContext) {
      const line = ctx.state.doc.lineAt(ctx.pos);
      const before = line.text.slice(0, ctx.pos - line.from);
      const word = ctx.matchBefore(/[a-zA-Z0-9_.-]*/);
      const from = word ? word.from : ctx.pos;

      if (before.includes("{") && !before.includes("}")) {
        const live = now.current.screen?.elements ?? [];
        if (/\bid:\s*[\w.-]*$/.test(before)) {
          const opts: Completion[] = live
            .filter((e) => e.id && plain(e.id))
            .map((e) => ({
              label: e.id as string,
              apply: scalar(e.id as string),
              type: "variable",
              detail: `${e.role} ${e.label ? `"${e.label}"` : ""}`,
            }));
          return { from, options: opts };
        }
        if (/\bt:\s*[\w.-]*$/.test(before)) {
          const opts: Completion[] = live
            .filter((e) => e.t && plain(e.t))
            .map((e) => ({
              label: e.t as string,
              apply: scalar(e.t as string),
              type: "constant",
              detail: e.label ?? e.role,
            }));
          return { from, options: opts };
        }
        if (/\btext:\s*[^,{}]*$/.test(before)) {
          const at = line.from + before.lastIndexOf("text:") + 5;
          const start = at + (before.slice(at - line.from).match(/^\s*/)?.[0].length ?? 0);
          const words = [...new Set(live.flatMap((e) => e.label?.split("\n")[0].trim() || []))].filter(plain);
          return { from: start, options: words.map((w) => ({ label: w, apply: scalar(w), type: "text" })) };
        }
        if (/[{,]\s*\w*$/.test(before)) {
          const keys = now.current.words?.selectorKeys ?? [];
          return { from, options: keys.map((k) => ({ label: k, apply: `${k}: `, type: "property" })) };
        }
        return null;
      }

      if (/^\s*-\s+[a-zA-Z]*$/.test(before)) {
        const verbs = now.current.words?.verbs ?? [];
        const options: Completion[] = verbs.map((v) => {
          const c: Completion = { label: v.name, type: "keyword", detail: v.detail ?? undefined };
          return SHAPES[v.name] ? snippetCompletion(SHAPES[v.name], c) : { ...c, apply: `${v.name}: ` };
        });
        return { from, options };
      }
      return null;
    }

    const state = EditorState.create({
      doc: now.current.yaml,
      extensions: [
        lineNumbers(),
        highlightActiveLine(),
        history(),
        yamlLang(),
        themeRef.current.of([makeEditorTheme(dark), colors(dark)]),
        autocompletion({ override: [completionSource] }),
        lintGutter(),
        EditorView.cspNonce.of(NONCE),
        keymap.of([
          ...defaultKeymap,
          ...historyKeymap,
          indentWithTab,
          {
            key: "Mod-s",
            run: () => {
              now.current.save();
              return true;
            },
          },
        ]),
        EditorView.updateListener.of((u) => {
          if (!u.docChanged) return;
          const text = u.state.doc.toString();
          if (text !== now.current.yaml) now.current.edit(text);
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

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    view.dispatch({ effects: themeRef.current.reconfigure([makeEditorTheme(dark), colors(dark)]) });
  }, [dark]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const doc = view.state.doc.toString();
    if (doc !== yaml) {
      // Only what differs, so the cursor and the rest of the text stay where they are.
      let from = 0;
      const least = Math.min(doc.length, yaml.length);
      while (from < least && doc[from] === yaml[from]) from++;
      let end = 0;
      while (end < least - from && doc[doc.length - 1 - end] === yaml[yaml.length - 1 - end]) end++;
      view.dispatch({
        changes: { from, to: doc.length - end, insert: yaml.slice(from, yaml.length - end) },
        effects: EditorView.scrollIntoView(from),
      });
    }
  }, [yaml]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const doc = view.state.doc;
    const found: Diagnostic[] = problems.map((p) => {
      const line = p.line ?? (p.step === null ? null : (steps[p.step]?.line ?? null)) ?? 1;
      const at = doc.line(Math.min(Math.max(line, 1), doc.lines));
      return { from: at.from, to: at.to, severity: "error", message: p.message };
    });
    view.dispatch(setDiagnostics(view.state, found));
    // Placed anew when the problems change; CodeMirror moves them with the text meanwhile.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [problems]);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <FileCode2 className="h-3.5 w-3.5 text-muted-foreground" />
          Flow
          {studio.dirty && <Badge variant="warning">Not saved</Badge>}
        </CardTitle>
        {onCollapse && (
          <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse">
            <PanelBottomClose className="h-3.5 w-3.5" />
          </Button>
        )}
      </CardHeader>

      <div className="cm-host min-h-0 flex-1 overflow-hidden" ref={hostRef} />

      {problems.length > 0 && (
        <div className="max-h-20 shrink-0 overflow-y-auto border-t border-border bg-rose-500/10 px-3 py-2 text-[11.5px] text-rose-700 dark:text-rose-300">
          {problems.map((p, i) => (
            <div key={i}>
              {p.line !== null && `Line ${p.line}: `}
              {p.line === null && p.step !== null && `Step ${p.step + 1}: `}
              {p.message}
            </div>
          ))}
        </div>
      )}

      <div className="max-h-[38%] shrink-0 overflow-y-auto border-t border-border bg-muted/30 p-2">
        {steps.length === 0 ? (
          <div className="px-1.5 py-1 text-xs text-muted-foreground">
            No steps yet. Click an element on the screen to add the first.
          </div>
        ) : (
          steps.map((s) => {
            const r = results[s.index]?.text === s.text ? results[s.index] : undefined;
            return (
              <div key={s.index} className="rounded-md px-2 py-0.5 hover:bg-accent">
                <div className="flex items-center justify-between gap-2 font-mono text-[11.5px]">
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      title={r?.status ?? "not run"}
                      className={cn(
                        "h-2 w-2 shrink-0 rounded-full bg-muted-foreground/35",
                        r?.status === "running" && "animate-pulse bg-indigo-500",
                        r?.status === "passed" && "bg-emerald-500",
                        r?.status === "failed" && "bg-rose-500",
                        r?.status === "warned" && "bg-amber-500",
                      )}
                    />
                    <span className="w-5 shrink-0 text-right text-muted-foreground">{s.index + 1}</span>
                    <span className="truncate" title={s.text}>
                      {s.text.replace(/\s*\n\s*/g, "  ")}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-0.5">
                    {r?.ms !== undefined && <span className="mr-1 text-[10.5px] text-muted-foreground">{r.ms} ms</span>}
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={studio.busy || !studio.running}
                      onClick={() => studio.runOne(s.index)}
                      title="Run this step, on the screen as it is"
                    >
                      <Play className="h-3 w-3" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={studio.busy}
                      onClick={() => studio.runTo(s.index)}
                      title="Start afresh, and run to here"
                    >
                      <SkipForward className="h-3 w-3" />
                    </Button>
                  </div>
                </div>
                {r?.failure && (
                  <div className="mb-1 ml-9 whitespace-pre-wrap break-words text-[11px] text-rose-600 dark:text-rose-400">
                    {r.failure.message}
                    {r.failure.nearest?.map((n) => (
                      <div key={n} className="font-mono text-muted-foreground">
                        nearest: {n}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </Card>
  );
}
