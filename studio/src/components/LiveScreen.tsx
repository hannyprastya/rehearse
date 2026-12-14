import { useMemo, useState } from "react";
import { PanelLeftClose, RefreshCw, Search, Smartphone } from "lucide-react";
import type { ElementView, ScreenView } from "../api/types";
import { cn } from "../lib/utils";
import { ActionPopover } from "./ActionPopover";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Input } from "./ui/input";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

interface Props {
  screen: ScreenView | null;
  apps: string[];
  activeApp: string;
  hoveredRef: string | null;
  selectedRef: string | null;
  running: boolean;
  onSelectApp: (app: string) => void;
  onHoverRef: (ref: string | null) => void;
  onSelectRef: (ref: string | null) => void;
  onRefresh: () => void;
  onExecuteStep: (yaml: string, mode: "run" | "insert") => void;
  onCollapse?: () => void;
}

export function LiveScreen({
  screen,
  apps,
  activeApp,
  hoveredRef,
  selectedRef,
  running,
  onSelectApp,
  onHoverRef,
  onSelectRef,
  onRefresh,
  onExecuteStep,
  onCollapse,
}: Props) {
  const [query, setQuery] = useState("");

  const displayWidth = 296;
  const scale = screen ? displayWidth / screen.width : 1;
  const displayHeight = screen ? Math.round(screen.height * scale) : 546;

  const matchedRefs = useMemo(() => {
    if (!screen || !query.trim()) return new Set<string>();
    const q = query.toLowerCase();
    return new Set(
      screen.elements
        .filter(
          (e) =>
            e.label?.toLowerCase().includes(q) ||
            e.id?.toLowerCase().includes(q) ||
            e.t?.toLowerCase().includes(q) ||
            e.role.toLowerCase().includes(q) ||
            e.ref.toLowerCase().includes(q)
        )
        .map((e) => e.ref)
    );
  }, [screen, query]);

  const hoveredEl: ElementView | undefined = screen?.elements.find((e) => e.ref === hoveredRef);
  const selectedEl: ElementView | undefined = screen?.elements.find((e) => e.ref === selectedRef);

  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <CardHeader className="shrink-0">
        <CardTitle>
          <Smartphone className="h-3.5 w-3.5 text-muted-foreground" />
          Live Screen
        </CardTitle>
        <div className="flex items-center gap-1.5">
          <Tabs value={activeApp} onValueChange={onSelectApp}>
            <TabsList className="h-7">
              {apps.map((app) => (
                <TabsTrigger key={app} value={app} className="h-6 px-2 text-[11px]">
                  {app}
                </TabsTrigger>
              ))}
            </TabsList>
          </Tabs>
          <Button variant="ghost" size="icon" onClick={onRefresh} title="Refresh screen">
            <RefreshCw className="h-3.5 w-3.5" />
          </Button>
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse Live Screen">
              <PanelLeftClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
      </CardHeader>

      <div className="flex items-center gap-2 border-b border-border px-3 py-2">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter elements by text, id, t:, role…"
            className="h-7 pl-8 text-xs"
          />
        </div>
        {query && (
          <Badge variant="outline" className="font-mono text-[10px]">
            {matchedRefs.size}
          </Badge>
        )}
      </div>

      <div
        className="relative flex flex-1 min-h-0 items-center justify-center overflow-auto bg-muted/40 p-4"
        onClick={() => onSelectRef(null)}
      >
        {screen ? (
          <div
            className="relative select-none overflow-hidden rounded-[22px] border-[5px] border-zinc-900 bg-black shadow-xl ring-1 ring-border dark:border-zinc-800"
            style={{ width: displayWidth, height: displayHeight }}
            onClick={(e) => e.stopPropagation()}
          >
            <img src={screen.screenshotUrl} alt={`${screen.app} screen`} className="pointer-events-none block h-full w-full" />
            <div className="absolute inset-0">
              {screen.elements.map((el) => {
                const isHovered = hoveredRef === el.ref;
                const isSelected = selectedRef === el.ref;
                const isMatched = matchedRefs.has(el.ref);
                return (
                  <div
                    key={el.ref}
                    className={cn(
                      "absolute cursor-pointer rounded-md border border-indigo-500/30 transition-colors",
                      isMatched && "border-2 border-amber-400 bg-amber-400/20",
                      isHovered && "z-10 border-2 border-indigo-500 bg-indigo-500/20",
                      isSelected && "z-20 border-2 border-emerald-400 bg-emerald-400/20"
                    )}
                    style={{
                      left: el.rect.x * scale,
                      top: el.rect.y * scale,
                      width: el.rect.width * scale,
                      height: el.rect.height * scale,
                    }}
                    onMouseEnter={() => onHoverRef(el.ref)}
                    onMouseLeave={() => onHoverRef(null)}
                    onClick={() => onSelectRef(el.ref)}
                  />
                );
              })}
            </div>
          </div>
        ) : (
          <div className="text-xs text-muted-foreground">Connecting to session…</div>
        )}

        {hoveredEl && !selectedEl && (
          <div className="pointer-events-none absolute inset-x-3 bottom-3 z-10 flex items-center justify-between gap-2 rounded-lg border border-border bg-popover/95 px-2.5 py-1.5 font-mono text-[11px] shadow-md backdrop-blur">
            <span className="truncate">
              <span className="text-muted-foreground">{hoveredEl.ref}</span> · {hoveredEl.role}{" "}
              {hoveredEl.label ? `"${hoveredEl.label}"` : ""}
            </span>
            <Badge variant="secondary" className="font-mono text-[10px]">
              {hoveredEl.selectorSummary}
            </Badge>
          </div>
        )}

        {selectedEl && (
          <ActionPopover
            element={selectedEl}
            running={running}
            onClose={() => onSelectRef(null)}
            onExecute={(yaml, mode) => {
              onExecuteStep(yaml, mode);
              onSelectRef(null);
            }}
          />
        )}
      </div>
    </Card>
  );
}
