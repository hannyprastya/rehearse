/** The YAML editor: a flow's, and the workspace file's. */
import { useEffect, useRef } from "react";
import { autocompletion, type CompletionContext, type CompletionResult } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab, redo, undo } from "@codemirror/commands";
import { yaml as yamlLang } from "@codemirror/lang-yaml";
import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { lintGutter, setDiagnostics, type Diagnostic } from "@codemirror/lint";
import { Compartment, EditorState, RangeSetBuilder, StateEffect, StateField } from "@codemirror/state";
import {
  Decoration,
  EditorView,
  GutterMarker,
  WidgetType,
  gutter,
  highlightActiveLine,
  keymap,
  layer,
  lineNumbers,
  type DecorationSet,
  type LayerMarker,
} from "@codemirror/view";
import { tags } from "@lezer/highlight";

export interface StepGutterItem {
  index: number;
  line: number;
  status?: "running" | "passed" | "failed" | "warned" | "skipped";
  ms?: number;
  failure?: { message: string; nearest?: string[] };
  canRunOne: boolean;
  canRunTo: boolean;
  runToTitle: string;
}

/** A step, and since when it has the status it has: what is new moves, and is not moved again when it is drawn again. */
interface StepItem extends StepGutterItem {
  since: number;
}

const setStepItems = StateEffect.define<StepGutterItem[]>();

const stepItemsField = StateField.define<StepItem[]>({
  create: () => [],
  update(items, tr) {
    for (const e of tr.effects) {
      if (!e.is(setStepItems)) continue;
      return e.value.map((s) => {
        const was = items.find((i) => i.index === s.index);
        // With no steps before, the editor has just opened, and nothing in it is new.
        const since = !was ? -FRESH : was.status === s.status ? was.since : performance.now();
        return { ...s, since };
      });
    }
    return items;
  },
});

/** How long a step's new status is news, in milliseconds. */
const FRESH = 600;

/** Has it move, from where it would be by now. */
function markFresh(el: HTMLElement, since: number) {
  const ago = performance.now() - since;
  if (ago >= FRESH) return;
  el.dataset.fresh = "";
  el.style.setProperty("--ago", `${-Math.round(ago)}ms`);
}

/** The colour behind the running step's line: it glides from one step's to the next's. */
class RunLine implements LayerMarker {
  constructor(
    readonly top: number,
    readonly height: number,
    readonly width: number,
    readonly on: boolean,
  ) {}

  eq(other: RunLine) {
    return this.top === other.top && this.height === other.height && this.width === other.width && this.on === other.on;
  }

  draw() {
    const el = document.createElement("div");
    el.className = "cm-step-run-line";
    this.update(el);
    return el;
  }

  update(el: HTMLElement) {
    el.style.top = `${this.top}px`;
    el.style.height = `${this.height}px`;
    el.style.width = `${this.width}px`;
    el.dataset.on = String(this.on);
    return true;
  }
}

function runLine() {
  /** Where the last one was, which it fades from, or glides from when another follows. */
  let last: number | null = null;
  return layer({
    above: false,
    update: (u) => u.docChanged || u.geometryChanged || u.transactions.some((tr) => tr.effects.some((e) => e.is(setStepItems))),
    markers(view) {
      const running = view.state.field(stepItemsField).find((s) => s.status === "running");
      if (running) last = running.line;
      if (last === null || last < 1 || last > view.state.doc.lines) return [];
      const block = view.lineBlockAt(view.state.doc.line(last).from);
      return [new RunLine(block.top + view.documentPadding.top, block.height, view.scrollDOM.clientWidth, running !== undefined)];
    },
  });
}

const PLAY_SVG =
  '<svg class="cm-step-go" viewBox="0 0 24 24" width="12" height="12" fill="currentColor" aria-hidden="true"><polygon points="6 4 20 12 6 20 6 4"/></svg>';

const SPINNER_SVG =
  '<svg class="cm-step-sign" viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>';

const sign = (d: string) =>
  `<svg class="cm-step-sign" viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path pathLength="1" d="${d}"/></svg>`;

const SIGNS: Partial<Record<NonNullable<StepGutterItem["status"]>, string>> = {
  passed: sign("M5 12.5l4.5 4.5L19 7.5"),
  failed: sign("M6.5 6.5l11 11M17.5 6.5l-11 11"),
  warned: sign("M12 4.5v9M12 19v.1"),
};

const SKIP_SVG =
  '<svg viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="5 4 15 12 5 20 5 4"/><line x1="19" y1="5" x2="19" y2="19"/></svg>';

class StepPlayMarker extends GutterMarker {
  constructor(
    readonly step: StepItem,
    readonly onRunOne: (index: number) => void,
    readonly onRunTo: (index: number) => void,
  ) {
    super();
  }

  eq(other: StepPlayMarker) {
    return (
      this.step.index === other.step.index &&
      this.step.status === other.step.status &&
      this.step.canRunOne === other.step.canRunOne &&
      this.step.canRunTo === other.step.canRunTo &&
      this.step.runToTitle === other.step.runToTitle
    );
  }

  toDOM() {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "cm-step-play";
    if (this.step.status) btn.dataset.status = this.step.status;
    btn.disabled = !this.step.canRunOne && !this.step.canRunTo;
    btn.title = this.step.canRunOne
      ? `Run step ${this.step.index + 1} on current screen${this.step.canRunTo ? " (Shift+click: restart & run to here)" : ""}`
      : this.step.canRunTo
        ? `Shift+click: ${this.step.runToTitle}`
        : "Start the app to run this step";
    btn.setAttribute("aria-label", `Run step ${this.step.index + 1}`);
    const { status } = this.step;
    btn.innerHTML = status === "running" ? SPINNER_SVG : `${(status && SIGNS[status]) ?? ""}${PLAY_SVG}`;
    markFresh(btn, this.step.since);
    btn.addEventListener("mousedown", (e) => e.preventDefault());
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      if (e.shiftKey && this.step.canRunTo) this.onRunTo(this.step.index);
      else if (this.step.canRunOne) this.onRunOne(this.step.index);
    });
    return btn;
  }
}

class StepMetaWidget extends WidgetType {
  constructor(
    readonly step: StepGutterItem,
    readonly onRunTo: (index: number) => void,
  ) {
    super();
  }

  eq(other: StepMetaWidget) {
    return (
      this.step.index === other.step.index &&
      this.step.status === other.step.status &&
      this.step.ms === other.step.ms &&
      this.step.canRunTo === other.step.canRunTo &&
      this.step.runToTitle === other.step.runToTitle
    );
  }

  toDOM() {
    const wrap = document.createElement("span");
    wrap.className = "cm-step-meta";
    if (this.step.status === "running") {
      const running = document.createElement("span");
      running.className = "cm-step-running-badge";
      running.textContent = "Running…";
      wrap.appendChild(running);
    } else if (this.step.ms !== undefined) {
      const ms = document.createElement("span");
      ms.className = "cm-step-ms";
      ms.textContent = `${this.step.ms} ms`;
      wrap.appendChild(ms);
    }
    const runTo = document.createElement("button");
    runTo.type = "button";
    runTo.className = "cm-step-run-to";
    runTo.disabled = !this.step.canRunTo;
    runTo.title = this.step.runToTitle;
    runTo.innerHTML = `${SKIP_SVG}<span>Run to here</span>`;
    runTo.addEventListener("mousedown", (e) => e.preventDefault());
    runTo.addEventListener("click", (e) => {
      e.stopPropagation();
      if (this.step.canRunTo) this.onRunTo(this.step.index);
    });
    wrap.appendChild(runTo);
    return wrap;
  }

  ignoreEvent() {
    return true;
  }
}

class StepFailureWidget extends WidgetType {
  constructor(
    readonly failure: { message: string; nearest?: string[] },
    readonly since: number,
  ) {
    super();
  }

  eq(other: StepFailureWidget) {
    return (
      this.failure.message === other.failure.message &&
      JSON.stringify(this.failure.nearest ?? []) === JSON.stringify(other.failure.nearest ?? [])
    );
  }

  toDOM() {
    const box = document.createElement("div");
    box.className = "cm-step-failure";
    markFresh(box, this.since);
    box.textContent = this.failure.message;
    for (const n of this.failure.nearest ?? []) {
      const line = document.createElement("div");
      line.className = "cm-step-failure-nearest";
      line.textContent = `nearest: ${n}`;
      box.appendChild(line);
    }
    return box;
  }

  ignoreEvent() {
    return false;
  }
}

function makeStepDecorations(onRunTo: (index: number) => void) {
  return StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update(decos, tr) {
      const changed = tr.docChanged || tr.effects.some((e) => e.is(setStepItems));
      if (!changed) return decos;
      const items = tr.state.field(stepItemsField);
      if (items.length === 0) return Decoration.none;
      const builder = new RangeSetBuilder<Decoration>();
      const sorted = [...items].sort((a, b) => a.line - b.line);
      for (const s of sorted) {
        if (s.line < 1 || s.line > tr.state.doc.lines) continue;
        const line = tr.state.doc.line(s.line);
        if (s.status === "running" || s.ms !== undefined || s.canRunTo) {
          builder.add(line.to, line.to, Decoration.widget({ widget: new StepMetaWidget(s, onRunTo), side: 1 }));
        }
        if (s.failure) {
          builder.add(
            line.to,
            line.to,
            Decoration.widget({ widget: new StepFailureWidget(s.failure, s.since), side: 2, block: true }),
          );
        }
      }
      return builder.finish();
    },
    provide: (f) => EditorView.decorations.from(f),
  });
}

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
  /** Steps in this flow, shown as play buttons in the gutter and inline timings/failures. */
  steps?: StepGutterItem[];
  onRunOne?: (index: number) => void;
  onRunTo?: (index: number) => void;
  complete: (ctx: CompletionContext) => CompletionResult | null;
  onChange: (text: string) => void;
  onSave: () => void;
}

/** Another file is another editor: give it a `key`, so that undo never brings back the last one's text. */
export function YamlEditor(props: Props) {
  const { text, dark, problems, steps } = props;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const viewRef = useRef<EditorView | null>(null);
  const themeRef = useRef(new Compartment());
  // The editor is made once, and reads what is true now from here.
  const now = useRef(props);
  now.current = props;

  useEffect(() => {
    if (!hostRef.current) return;
    const withSteps = now.current.steps !== undefined;
    const runOne = (i: number) => now.current.onRunOne?.(i);
    const runTo = (i: number) => now.current.onRunTo?.(i);
    const stepExtensions = withSteps
      ? [
          stepItemsField,
          gutter({
            class: "cm-step-gutter",
            lineMarker(view, line) {
              const lineNo = view.state.doc.lineAt(line.from).number;
              const step = view.state.field(stepItemsField).find((s) => s.line === lineNo);
              return step ? new StepPlayMarker(step, runOne, runTo) : null;
            },
            lineMarkerChange(update) {
              return update.docChanged || update.transactions.some((tr) => tr.effects.some((e) => e.is(setStepItems)));
            },
          }),
          makeStepDecorations(runTo),
          runLine(),
        ]
      : [];

    const state = EditorState.create({
      doc: now.current.text,
      extensions: [
        lineNumbers(),
        ...stepExtensions,
        highlightActiveLine(),
        EditorView.lineWrapping,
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
    if (now.current.steps) {
      view.dispatch({ effects: setStepItems.of(now.current.steps) });
    }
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

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !steps) return;
    if (view.state.field(stepItemsField, false) === undefined) return;
    view.dispatch({ effects: setStepItems.of(steps) });
  }, [steps]);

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
