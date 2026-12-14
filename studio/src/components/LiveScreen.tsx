import { useEffect, useMemo, useRef, useState } from "react";
import { PanelLeftClose, Play, RefreshCw, Search, Smartphone } from "lucide-react";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { describe } from "./describe";
import { ElementSteps } from "./ElementSteps";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Input } from "./ui/input";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

interface Props {
  studio: Studio;
  hovered: string | null;
  selected: string | null;
  onHover: (ref: string | null) => void;
  onSelect: (ref: string | null) => void;
  onCollapse?: () => void;
}

/** The size of an element's content, as it changes. */
function useSize() {
  const ref = useRef<HTMLDivElement | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    if (!ref.current) return;
    const o = new ResizeObserver(([e]) => setSize({ width: e.contentRect.width, height: e.contentRect.height }));
    o.observe(ref.current);
    return () => o.disconnect();
  }, []);
  return { ref, size };
}

export function LiveScreen({ studio, hovered, selected, onHover, onSelect, onCollapse }: Props) {
  const { screen, session } = studio;
  const [query, setQuery] = useState("");
  const { ref: room, size } = useSize();

  const scale = screen ? Math.min(size.width / screen.width, size.height / screen.height) || 0 : 0;

  const matched = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!screen || !q) return new Set<string>();
    return new Set(
      screen.elements
        .filter((e) => [e.label, e.value, e.id, e.t, e.role, e.ref].some((w) => w?.toLowerCase().includes(q)))
        .map((e) => e.ref),
    );
  }, [screen, query]);

  // The largest first, so a small element is never under the one that holds it.
  const outlined = useMemo(
    () =>
      [...(screen?.elements ?? [])].sort((a, b) => b.rect.width * b.rect.height - a.rect.width * a.rect.height),
    [screen],
  );

  const hoveredElement = screen?.elements.find((e) => e.ref === hovered);
  const selectedElement = screen?.elements.find((e) => e.ref === selected);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <Smartphone className="h-3.5 w-3.5 text-muted-foreground" />
          Screen
        </CardTitle>
        <div className="flex min-w-0 items-center gap-1.5">
          {studio.apps.length > 1 && (
            <Tabs value={studio.app} onValueChange={(a) => (onSelect(null), studio.pickApp(a))}>
              <TabsList className="h-7">
                {studio.apps.map((a) => (
                  <TabsTrigger key={a} value={a} className="h-6 px-2 text-[11px]">
                    {a}
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>
          )}
          <Button variant="ghost" size="icon" disabled={!studio.running} onClick={studio.look} title="Look again">
            <RefreshCw className="h-3.5 w-3.5" />
          </Button>
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse">
              <PanelLeftClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      </CardHeader>

      <div className="flex shrink-0 items-center gap-2 border-b border-border px-3 py-2">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Find an element by its words, id, t or role"
            className="h-7 pl-8 text-xs"
          />
        </div>
        {query.trim() && <Badge variant="outline">{matched.size} found</Badge>}
      </div>

      {screen && studio.stale && (
        <div className="shrink-0 border-b border-border bg-amber-500/10 px-3 py-1.5 text-[11px] text-amber-800 dark:text-amber-300">
          This may no longer be what the app shows. {studio.stale}
        </div>
      )}
      <div className="min-h-0 flex-1 bg-muted/40 p-3" onClick={() => onSelect(null)}>
        <div ref={room} className="flex h-full w-full items-start justify-center overflow-hidden">
          {screen && scale > 0 ? (
            <div
              className="relative shrink-0 select-none overflow-hidden rounded-md bg-white shadow-lg ring-1 ring-border"
              style={{ width: screen.width * scale, height: screen.height * scale }}
              onClick={(e) => e.stopPropagation()}
            >
              {screen.picture && (
                <img src={screen.picture} alt={`${screen.app}'s screen`} className="pointer-events-none block h-full w-full" />
              )}
              {outlined.map((el) => (
                <div
                  key={el.ref}
                  data-ref={el.ref}
                  title={describe(el)}
                  className={cn(
                    "absolute cursor-pointer rounded-[3px] border border-indigo-500/30 transition-colors",
                    matched.has(el.ref) && "border-2 border-amber-400 bg-amber-400/20",
                    hovered === el.ref && "border-2 border-indigo-500 bg-indigo-500/20",
                    selected === el.ref && "border-2 border-emerald-500 bg-emerald-400/20",
                  )}
                  style={{
                    left: el.rect.x * scale,
                    top: el.rect.y * scale,
                    width: el.rect.width * scale,
                    height: el.rect.height * scale,
                  }}
                  onMouseEnter={() => onHover(el.ref)}
                  onMouseLeave={() => onHover(null)}
                  onClick={() => onSelect(el.ref)}
                />
              ))}
            </div>
          ) : (
            <Waiting studio={studio} />
          )}
        </div>
      </div>

      <div className="min-h-28 shrink-0 border-t border-border px-3 py-2.5">
        {selectedElement ? (
          <ElementSteps
            key={selectedElement.ref}
            element={selectedElement}
            busy={studio.busy}
            onClose={() => onSelect(null)}
            onRun={(s) => (studio.runAndAdd(s), onSelect(null))}
            onAdd={(s) => (studio.add(s), onSelect(null))}
          />
        ) : (
          <div className="truncate font-mono text-[11px] text-muted-foreground">
            {hoveredElement
              ? describe(hoveredElement)
              : session.state === "running"
                ? "Click an element for the steps that fit it."
                : "The app is not running."}
          </div>
        )}
      </div>
    </Card>
  );
}

/** In the screen's place, when there is none: why, and what to do. */
function Waiting({ studio }: { studio: Studio }) {
  const { session } = studio;
  const start = (
    <Button size="sm" disabled={studio.path === null || studio.busy} onClick={studio.start}>
      <Play className="h-3 w-3" /> Start the app
    </Button>
  );
  return (
    <div className="flex max-h-full max-w-sm flex-col items-center gap-3 overflow-y-auto pt-16 text-center text-xs text-muted-foreground">
      {session.state === "starting" && <div>Starting the app: its setup, then itself. The log shows how far it is.</div>}
      {session.state === "running" && <div>Looking at the screen…</div>}
      {session.state === "none" && (
        <>
          <div>Start the app to see its screen here. It starts with the open flow's setup; none of its steps run.</div>
          {start}
        </>
      )}
      {session.state === "ended" && (
        <>
          <div>The session was ended outside Studio, by `rehearse test` or `rehearse session stop`.</div>
          {start}
        </>
      )}
      {session.state === "failed" && (
        <>
          <div className="w-full whitespace-pre-wrap rounded-md border border-rose-500/25 bg-rose-500/10 p-2.5 text-left text-rose-700 dark:text-rose-300">
            <strong>The app did not start.</strong> {session.failure.message}
          </div>
          {start}
        </>
      )}
    </div>
  );
}
