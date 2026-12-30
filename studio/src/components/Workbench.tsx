import { useEffect, useRef } from "react";
import { Braces, ListTree, PanelRightClose, Sparkles, Terminal } from "lucide-react";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { AiPanel } from "./AiPanel";
import { describe } from "./describe";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Glide } from "./ui/glide";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

interface Props {
  studio: Studio;
  /** The element the running step is for. */
  aimed: string | null;
  hovered: string | null;
  selected: string | null;
  onHover: (ref: string | null) => void;
  onSelect: (ref: string | null) => void;
  onCollapse?: () => void;
}

export function Workbench({ studio, aimed, hovered, selected, onHover, onSelect, onCollapse }: Props) {
  const { screen, log, vars } = studio;
  const logs = useRef<HTMLDivElement | null>(null);
  // Follows the log's end, unless it was scrolled back to read.
  const atEnd = useRef(true);
  useEffect(() => {
    if (logs.current && atEnd.current) logs.current.scrollTop = logs.current.scrollHeight;
  }, [log]);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <Tabs defaultValue="tree" className="flex h-full flex-col">
        <div className="flex shrink-0 items-center justify-between gap-1.5 border-b border-border px-2.5 py-2">
          <TabsList className="flex-1">
            <TabsTrigger value="tree" className="flex-1">
              <ListTree className="h-3 w-3" /> Tree
            </TabsTrigger>
            <TabsTrigger value="log" className="flex-1">
              <Terminal className="h-3 w-3" /> Log
            </TabsTrigger>
            <TabsTrigger value="vars" className="flex-1">
              <Braces className="h-3 w-3" /> Variables
            </TabsTrigger>
            <TabsTrigger value="ai" className="flex-1">
              <Sparkles className="h-3 w-3" /> AI
            </TabsTrigger>
          </TabsList>
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse">
              <PanelRightClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>

        <TabsContent value="tree">
          <div className="relative min-h-0 flex-1 overflow-auto p-2 font-mono text-xs">
            <Glide to="[data-on=true]" className="rounded-md bg-indigo-500/15 ring-1 ring-indigo-500/35" />
            {!screen && <div className="p-2 font-sans text-xs text-muted-foreground">No screen to read yet.</div>}
            {screen?.elements.map((el) => (
              <div
                key={el.ref}
                data-on={aimed === el.ref}
                className={cn(
                  "relative cursor-pointer truncate rounded-md py-1 pr-2",
                  hovered === el.ref && "bg-accent",
                  selected === el.ref && "bg-primary text-primary-foreground",
                )}
                style={{ paddingLeft: 8 + Math.min(el.depth, 12) * 12 }}
                title={describe(el)}
                onMouseEnter={() => onHover(el.ref)}
                onMouseLeave={() => onHover(null)}
                onClick={() => onSelect(el.ref)}
              >
                <span className="font-semibold">{el.role}</span> {el.label && `"${el.label}"`}
                <span className="opacity-60">
                  {el.value && ` value="${el.value}"`}
                  {!el.label && !el.value && el.hint && ` hint="${el.hint}"`}
                  {el.id && ` id=${el.id}`}
                  {el.t && ` t=${el.t}`}
                </span>
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="log" forceMount className="data-[state=inactive]:hidden">
          <div
            ref={logs}
            className="min-h-0 flex-1 overflow-y-auto font-mono text-xs"
            onScroll={(e) => {
              const b = e.currentTarget;
              atEnd.current = b.scrollHeight - b.scrollTop - b.clientHeight < 24;
            }}
          >
            {log.map((l) => (
              <div
                key={l.id}
                className={cn(
                  "flex gap-2 border-b border-border/60 px-3 py-1",
                  l.level === "error" && "bg-rose-500/10 text-rose-700 dark:text-rose-400",
                  l.level === "warning" && "bg-amber-500/10 text-amber-700 dark:text-amber-400",
                )}
              >
                <span className="shrink-0 text-muted-foreground">{new Date(l.time).toTimeString().slice(0, 8)}</span>
                <span className="min-w-0 whitespace-pre-wrap break-words">
                  {l.app && <span className="mr-1.5 font-semibold">[{l.app}]</span>}
                  {l.message}
                </span>
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="vars">
          <div className="min-h-0 flex-1 overflow-y-auto font-mono text-xs">
            {Object.keys(vars).length === 0 && (
              <div className="p-4 font-sans text-muted-foreground">
                No variables. A flow's `vars:` are here, and what its `read` steps find.
              </div>
            )}
            {Object.entries(vars).map(([k, v]) => (
              <div key={k} className="flex gap-3 border-b border-border/60 px-3 py-1.5">
                <span className="w-2/5 shrink-0 break-words font-medium">{k}</span>
                <span className="min-w-0 break-words text-muted-foreground">
                  {typeof v === "string" ? v : JSON.stringify(v)}
                </span>
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="ai" forceMount className="data-[state=inactive]:hidden">
          <AiPanel studio={studio} />
        </TabsContent>
      </Tabs>
    </Card>
  );
}
