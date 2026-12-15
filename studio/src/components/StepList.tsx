import { useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Copy, FolderInput, GripVertical, Pencil, Play, SkipForward, Trash2 } from "lucide-react";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { ShareSteps } from "./Dialogs";
import { StepForm } from "./StepForm";
import { Spinner } from "./ui/activity";
import { Button } from "./ui/button";

/** Split a step's first line into its verb (e.g. `tap`) and its rest for cleaner scanning. */
function splitStep(text: string): { verb: string | null; rest: string } {
  const flat = text.replace(/\s*\n\s*/g, "  ").trim();
  const m = flat.match(/^([a-zA-Z][\w-]*):\s*(.*)$/);
  return m ? { verb: m[1], rest: m[2] } : { verb: null, rest: flat };
}

/** The flow's steps, to run, move and change with no YAML. */
export function StepList({ studio }: { studio: Studio }) {
  const { steps, results, chosen, busy } = studio;
  const [editing, setEditing] = useState<number | null>(null);
  const [sharing, setSharing] = useState(false);
  const [dragged, setDragged] = useState<number | null>(null);
  const [over, setOver] = useState<number | null>(null);
  const runningRow = useRef<HTMLDivElement | null>(null);

  const runningIndex = Object.entries(results).find(([, r]) => r.status === "running")?.[0];
  useEffect(() => {
    if (runningIndex !== undefined) runningRow.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [runningIndex]);

  const one = chosen && chosen.from === chosen.to ? chosen.from : null;
  // A form is for the step it was opened on.
  useEffect(() => {
    if (editing !== null && editing !== one) setEditing(null);
  }, [editing, one]);

  function choose(index: number, extend: boolean) {
    if (extend && chosen) {
      return studio.choose({ from: Math.min(chosen.from, index), to: Math.max(chosen.to, index) });
    }
    studio.choose(one === index ? null : { from: index, to: index });
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-muted/20">
      <div className="flex min-h-9 shrink-0 items-center justify-between gap-2 border-b border-border/60 px-2.5 py-1">
        {chosen ? (
          <div className="flex min-w-0 items-center gap-0.5">
            <span className="mr-1 truncate text-xs text-muted-foreground">
              {one !== null ? `Step ${one + 1}` : `Steps ${chosen.from + 1} to ${chosen.to + 1}`}
            </span>
            {one !== null && (
              <>
                <Tool title="Change it" onClick={() => setEditing(editing === one ? null : one)}>
                  <Pencil />
                </Tool>
                <Tool title="Move up" disabled={one === 0} onClick={() => studio.move(one, one - 1)}>
                  <ArrowUp />
                </Tool>
                <Tool title="Move down" disabled={one === steps.length - 1} onClick={() => studio.move(one, one + 1)}>
                  <ArrowDown />
                </Tool>
                <Tool title="Duplicate" onClick={() => studio.duplicate(one)}>
                  <Copy />
                </Tool>
              </>
            )}
            <Tool title="Put in a shared file, for other flows to use too" onClick={() => setSharing(true)}>
              <FolderInput />
            </Tool>
            <Tool title="Delete (undo with Ctrl+Z)" onClick={studio.removeChosen}>
              <Trash2 />
            </Tool>
          </div>
        ) : (
          <span className="truncate text-xs text-muted-foreground">
            {steps.length === 0 ? "No steps yet" : `${steps.length} step${steps.length === 1 ? "" : "s"}. Click to edit, drag to reorder`}
          </span>
        )}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto p-1.5">
        {steps.length === 0 && (
          <div className="px-1.5 py-1 text-xs text-muted-foreground">Click an element on the screen to add the first step.</div>
        )}
        {steps.map((s) => {
          const r = results[s.index]?.text === s.text ? results[s.index] : undefined;
          const isRunning = r?.status === "running";
          const isChosen = chosen !== null && chosen.from <= s.index && s.index <= chosen.to;
          const { verb, rest } = splitStep(s.text);
          return (
            <div key={s.index} ref={isRunning ? runningRow : undefined}>
              <div
                role="option"
                aria-selected={isChosen}
                draggable
                onDragStart={(e) => {
                  setDragged(s.index);
                  e.dataTransfer.effectAllowed = "move";
                }}
                onDragOver={(e) => {
                  if (dragged === null) return;
                  e.preventDefault();
                  setOver(s.index);
                }}
                onDragEnd={() => (setDragged(null), setOver(null))}
                onDrop={(e) => {
                  e.preventDefault();
                  if (dragged !== null) studio.move(dragged, s.index);
                  setDragged(null);
                  setOver(null);
                }}
                onClick={(e) => choose(s.index, e.shiftKey)}
                onDoubleClick={() => {
                  studio.choose({ from: s.index, to: s.index });
                  setEditing(s.index);
                }}
                className={cn(
                  "group cursor-pointer select-none rounded-md px-1.5 py-1 hover:bg-accent",
                  isChosen && "bg-accent ring-1 ring-ring/50",
                  isRunning && "bg-indigo-500/12 ring-1 ring-indigo-500/35 hover:bg-indigo-500/15",
                  over === s.index && dragged !== null && dragged !== s.index && "ring-2 ring-indigo-500",
                )}
              >
                <div className="flex items-center justify-between gap-2 font-mono text-xs">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <GripVertical className="h-3.5 w-3.5 shrink-0 cursor-grab text-muted-foreground/50 group-hover:text-muted-foreground" />
                    {isRunning ? (
                      <Spinner className="h-3 w-3 text-indigo-500" />
                    ) : (
                      <span
                        title={r?.status ?? "not run"}
                        className={cn(
                          "h-2 w-2 shrink-0 rounded-full bg-muted-foreground/35",
                          r?.status === "passed" && "bg-emerald-500",
                          r?.status === "failed" && "bg-rose-500",
                          r?.status === "warned" && "bg-amber-500",
                        )}
                      />
                    )}
                    <span className="w-5 shrink-0 text-right text-muted-foreground">{s.index + 1}</span>
                    {verb && (
                      <span className="shrink-0 rounded bg-blue-500/15 px-1.5 py-0.5 text-[11px] font-medium text-blue-700 dark:text-blue-300">
                        {verb}
                      </span>
                    )}
                    <span className="truncate text-foreground/90" title={s.text}>
                      {rest}
                    </span>
                  </div>
                  <div className="flex shrink-0 items-center gap-0.5" onClick={(e) => e.stopPropagation()}>
                    {isRunning && <span className="mr-1 font-sans text-[11px] font-medium text-indigo-600 dark:text-indigo-400">Running…</span>}
                    {!isRunning && r?.ms !== undefined && <span className="mr-1 text-xs text-muted-foreground">{r.ms} ms</span>}
                    <Tool
                      title="Run this step, on the screen as it is"
                      disabled={busy || !studio.running}
                      onClick={() => studio.runOne(s.index)}
                    >
                      <Play />
                    </Tool>
                    <Tool
                      title={studio.leftOut ?? (studio.isShared ? "Shared steps run in a flow" : "Start afresh, and run to here")}
                      disabled={busy || studio.leftOut !== null || studio.isShared}
                      onClick={() => studio.runTo(s.index)}
                    >
                      <SkipForward />
                    </Tool>
                  </div>
                </div>
                {r?.failure && (
                  <div className="mb-1 ml-12 whitespace-pre-wrap break-words text-xs text-rose-600 dark:text-rose-400">
                    {r.failure.message}
                    {r.failure.nearest?.map((n) => (
                      <div key={n} className="font-mono text-muted-foreground">
                        nearest: {n}
                      </div>
                    ))}
                  </div>
                )}
              </div>
              {editing === s.index && <StepForm key={s.text} studio={studio} step={s} onClose={() => setEditing(null)} />}
            </div>
          );
        })}
        {chosen && (
          <Button
            variant="ghost"
            onClick={() => studio.choose(null)}
            className="mt-1 h-auto w-full justify-start px-2 py-1 text-left text-xs font-normal whitespace-normal text-muted-foreground"
          >
            New steps go after step {chosen.to + 1}. Click here to add at the end again.
          </Button>
        )}
      </div>

      {sharing && chosen && (
        <ShareSteps
          taken={[...studio.shared, ...(studio.info?.flows ?? [])]}
          beside={studio.path ?? ""}
          onClose={() => setSharing(false)}
          onShare={(name, file) => {
            setSharing(false);
            studio.share(name, file);
          }}
        />
      )}
    </div>
  );
}

function Tool({
  title,
  disabled,
  onClick,
  children,
}: {
  title: string;
  disabled?: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <Button variant="ghost" size="icon" className="h-6 w-6 [&_svg]:h-3.5 [&_svg]:w-3.5" disabled={disabled} onClick={onClick} title={title}>
      {children}
    </Button>
  );
}
