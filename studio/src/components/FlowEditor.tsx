import { useEffect, useMemo, useRef } from "react";
import { autocompletion, type Completion, type CompletionContext } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { yaml as yamlLang } from "@codemirror/lang-yaml";
import { defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { linter, type Diagnostic } from "@codemirror/lint";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, highlightActiveLine, keymap, lineNumbers } from "@codemirror/view";
import { FileCode2, PanelBottomClose, Play, SkipForward } from "lucide-react";
import type { FlowDiagnostic, SchemaCompletion, ScreenView, StepStatus } from "../api/types";
import { cn } from "../lib/utils";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";

export interface ParsedStepLine {
  index: number;
  line: number;
  yaml: string;
}

export function extractSteps(yamlText: string): ParsedStepLine[] {
  const lines = yamlText.split("\n");
  const out: ParsedStepLine[] = [];
  let inSteps = false;
  for (let i = 0; i < lines.length; i++) {
    const raw = lines[i];
    if (/^steps\s*:/.test(raw)) {
      inSteps = true;
      continue;
    }
    if (inSteps && /^[a-zA-Z0-9_]+\s*:/.test(raw)) {
      inSteps = false;
      continue;
    }
    if (inSteps && /^\s*-\s+\S/.test(raw)) {
      out.push({ index: out.length, line: i + 1, yaml: raw.trim() });
    }
  }
  return out;
}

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
  value: string;
  dark: boolean;
  dirty: boolean;
  running: boolean;
  schema: SchemaCompletion | null;
  screen: ScreenView | null;
  diagnostics: FlowDiagnostic[];
  stepStatuses: Record<number, { status: StepStatus; durationMs: number; error?: string }>;
  onChange: (next: string) => void;
  onSave: () => void;
  onRunSingle: (step: ParsedStepLine) => void;
  onRunToHere: (stepIndex: number) => void;
  onCollapse?: () => void;
}

export function FlowEditor({
  value,
  dark,
  dirty,
  running,
  schema,
  screen,
  diagnostics,
  stepStatuses,
  onChange,
  onSave,
  onRunSingle,
  onRunToHere,
  onCollapse,
}: Props) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const themeCompRef = useRef(new Compartment());

  const schemaRef = useRef(schema);
  const screenRef = useRef(screen);
  const diagsRef = useRef(diagnostics);
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);

  schemaRef.current = schema;
  screenRef.current = screen;
  diagsRef.current = diagnostics;
  onChangeRef.current = onChange;
  onSaveRef.current = onSave;

  const parsedSteps = useMemo(() => extractSteps(value), [value]);

  useEffect(() => {
    if (!hostRef.current) return;

    function completionSource(ctx: CompletionContext) {
      const line = ctx.state.doc.lineAt(ctx.pos);
      const before = line.text.slice(0, ctx.pos - line.from);
      const word = ctx.matchBefore(/[a-zA-Z0-9_.-]*/);
      const from = word ? word.from : ctx.pos;

      if (before.includes("{") && !before.includes("}")) {
        const live = screenRef.current?.elements ?? [];
        if (/\bid:\s*[\w-]*$/.test(before)) {
          const opts: Completion[] = live
            .filter((e) => e.id)
            .map((e) => ({
              label: e.id as string,
              type: "variable",
              detail: `${e.role} ${e.label ? `"${e.label}"` : ""}`,
            }));
          return { from, options: opts };
        }
        if (/\bt:\s*[\w.-]*$/.test(before)) {
          const opts: Completion[] = live
            .filter((e) => e.t)
            .map((e) => ({
              label: e.t as string,
              type: "constant",
              detail: e.label ?? e.role,
            }));
          return { from, options: opts };
        }
        const keyOpts: Completion[] = (schemaRef.current?.selectorKeys ?? []).map((k) => ({
          label: `${k.name}: `,
          type: "property",
          detail: k.detail,
        }));
        return { from, options: keyOpts };
      }

      if (/^\s*-\s+[a-zA-Z]*$/.test(before) || ctx.explicit) {
        const verbOpts: Completion[] = (schemaRef.current?.verbs ?? []).map((v) => ({
          label: v.name,
          apply: v.snippet,
          type: "keyword",
          detail: v.detail,
        }));
        return { from, options: verbOpts };
      }

      return null;
    }

    const flowLinter = linter((view) => {
      const list: Diagnostic[] = [];
      for (const d of diagsRef.current) {
        if (d.line >= 1 && d.line <= view.state.doc.lines) {
          const ln = view.state.doc.line(d.line);
          list.push({ from: ln.from, to: ln.to, severity: d.severity, message: d.message });
        }
      }
      return list;
    });

    const state = EditorState.create({
      doc: value,
      extensions: [
        lineNumbers(),
        highlightActiveLine(),
        history(),
        yamlLang(),
        themeCompRef.current.of(makeEditorTheme(dark)),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        autocompletion({ override: [completionSource] }),
        flowLinter,
        keymap.of([
          ...defaultKeymap,
          ...historyKeymap,
          indentWithTab,
          {
            key: "Mod-s",
            run: () => {
              onSaveRef.current();
              return true;
            },
          },
        ]),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) onChangeRef.current(u.state.doc.toString());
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
    view.dispatch({ effects: themeCompRef.current.reconfigure(makeEditorTheme(dark)) });
  }, [dark]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (current !== value) {
      view.dispatch({ changes: { from: 0, to: current.length, insert: value } });
    }
  }, [value]);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <FileCode2 className="h-3.5 w-3.5 text-muted-foreground" />
          Flow YAML
          {dirty && <Badge variant="warning">Unsaved</Badge>}
        </CardTitle>
        <div className="flex items-center gap-2 text-[11px] text-muted-foreground">
          <span className="hidden sm:inline">Ctrl+Space autocomplete</span>
          <Badge variant="outline">{parsedSteps.length} steps</Badge>
          {diagnostics.length > 0 && (
            <Badge variant="destructive">
              {diagnostics.length} issue{diagnostics.length > 1 ? "s" : ""}
            </Badge>
          )}
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse Flow Editor">
              <PanelBottomClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      </CardHeader>

      <div className="cm-host flex-1 min-h-0 overflow-hidden" ref={hostRef} />

      <div className="shrink-0 max-h-44 overflow-y-auto border-t border-border bg-muted/30 p-2.5">
        <div className="mb-1.5 flex items-center justify-between px-1.5 text-[10.5px] font-semibold uppercase tracking-wider text-muted-foreground">
          <span>Step Runner</span>
          <span>Run step / Run to here</span>
        </div>
        {parsedSteps.length === 0 ? (
          <div className="px-1.5 py-2 text-xs text-muted-foreground">
            Click any element on the Live Screen to record your first step.
          </div>
        ) : (
          <div className="space-y-0.5">
            {parsedSteps.map((st) => {
              const res = stepStatuses[st.index];
              return (
                <div
                  key={`${st.index}-${st.line}`}
                  className="group flex items-center justify-between gap-2 rounded-md px-2 py-1 font-mono text-[11.5px] hover:bg-accent"
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <span
                      className={cn(
                        "h-2 w-2 shrink-0 rounded-full bg-muted-foreground/35",
                        res?.status === "passed" && "bg-emerald-500",
                        res?.status === "failed" && "bg-rose-500",
                        res?.status === "warned" && "bg-amber-500"
                      )}
                    />
                    <span className="w-5 shrink-0 text-muted-foreground">#{st.index + 1}</span>
                    <span className="truncate" title={st.yaml}>
                      {st.yaml.replace(/^-\s*/, "")}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    {res && (
                      <span
                        className={cn(
                          "mr-1 text-[10.5px] text-muted-foreground",
                          res.status === "failed" && "text-rose-500 font-medium"
                        )}
                      >
                        {res.durationMs}ms
                      </span>
                    )}
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={running}
                      onClick={() => onRunSingle(st)}
                      title="Run this step"
                    >
                      <Play className="h-3 w-3" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-6 w-6"
                      disabled={running}
                      onClick={() => onRunToHere(st.index)}
                      title="Restart fresh & run to here"
                    >
                      <SkipForward className="h-3 w-3" />
                    </Button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </Card>
  );
}
