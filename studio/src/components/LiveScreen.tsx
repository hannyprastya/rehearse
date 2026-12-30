import { useEffect, useMemo, useRef, useState } from "react";
import { Circle, PanelLeftClose, Play, RefreshCw, Search, Smartphone, X } from "lucide-react";
import type { ElementView, Step } from "../api/types";
import { askedFirst, verbIn } from "../lib/fitting";
import type { AimNow } from "../lib/useAim";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { forApp } from "./AddStep";
import { describe } from "./describe";
import { ElementSteps } from "./ElementSteps";
import { GivenForm } from "./GivenForm";
import { Spinner, useElapsed } from "./ui/activity";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { Input } from "./ui/input";
import { Logo } from "./ui/logo";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

interface Props {
  studio: Studio;
  /** Where the running step is on the screen, when that is plain. */
  aim: AimNow | null;
  hovered: string | null;
  selected: string | null;
  onHover: (ref: string | null) => void;
  onSelect: (ref: string | null) => void;
  /** Clicks and typing on the screen are steps at once. */
  recording: boolean;
  onRecording: (on: boolean) => void;
  /** Writes in Settings where a secret is read from. */
  onSecretSetup: (name: string) => void;
  onCollapse?: () => void;
}

/** The sizes a web page can be shown in: a step of the flow, so it replays in the same one. */
const SIZES = [
  { name: "Desktop", width: 1280, height: 900 },
  { name: "Tablet", width: 820, height: 1180 },
  { name: "Phone", width: 390, height: 844 },
];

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

export function LiveScreen({
  studio,
  aim,
  hovered,
  selected,
  onHover,
  onSelect,
  recording,
  onRecording,
  onSecretSetup,
  onCollapse,
}: Props) {
  const { screen, session, pointing } = studio;
  const [query, setQuery] = useState("");
  const { ref: room, size: space } = useSize();

  const scale = screen ? Math.min(space.width / screen.width, space.height / screen.height) || 0 : 0;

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

  /** Where the screen was touched just now, by a step or by the person recording, in the picture's own size. */
  const [touched, setTouched] = useState<Array<{ id: number; x: number; y: number }>>([]);
  const touches = useRef(0);
  const touch = (x: number, y: number) => setTouched((all) => [...all, { id: touches.current++, x, y }]);

  // Kept once the step is over, so that the next one's glides from there.
  const lastAim = useRef<AimNow | null>(null);
  if (aim) lastAim.current = aim;
  const stepping = aim?.touches && aim.status === "running" ? aim.index : null;
  useEffect(() => {
    if (stepping === null || !lastAim.current) return;
    const { x, y, width, height } = lastAim.current.element.rect;
    touch(x + width / 2, y + height / 2);
  }, [stepping]);

  /** A click on an element: what it means depends on what the person is doing. */
  function click(el: ElementView, check: boolean) {
    if (pointing !== null) return studio.pointAt(el.selector);
    studio.leaveChooser();
    if (!recording) return onSelect(el.ref);
    if (studio.busy) return;
    const fits = (v: string) => el.steps.find((f) => verbIn(f.step) === v)?.step;
    if (check && fits("see")) return studio.runAndAdd(fits("see") as Step);
    // A field asks what to type, or which file; anything else is tapped.
    const tap = askedFirst(el.steps) ? undefined : fits("tap");
    if (tap) studio.runAndAdd(tap);
    else onSelect(el.ref);
  }

  // The wheel turns by many small steps: one scroll is taken once it rests.
  const turned = useRef<{ by: number; timer: number }>({ by: 0, timer: 0 });
  function wheel(by: number) {
    if (!recording || pointing !== null) return;
    const t = turned.current;
    t.by += by;
    window.clearTimeout(t.timer);
    t.timer = window.setTimeout(() => {
      const direction = t.by > 0 ? "down" : "up";
      t.by = 0;
      if (!studio.busy) studio.runAndAdd(forApp(studio, { scroll: direction }));
    }, 250);
  }

  // Enter submits, as it would with the app's own window in front; a field of Studio's keeps its own.
  const press = useRef<(key: string) => void>(() => {});
  press.current = (key) => {
    if (recording && studio.running && !studio.busy) studio.runAndAdd(forApp(studio, { key }));
  };
  useEffect(() => {
    if (!recording) return;
    const down = (e: KeyboardEvent) => {
      const at = e.target instanceof HTMLElement ? e.target : null;
      if (at?.closest("input, textarea, select, button, [contenteditable], dialog")) return;
      const key = ({ Enter: "enter", Tab: "tab", Escape: "escape", Backspace: "backspace" } as Record<string, string>)[e.key];
      if (!key || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      press.current(key);
    };
    window.addEventListener("keydown", down);
    return () => window.removeEventListener("keydown", down);
  }, [recording]);

  const web = session.state === "running" && session.platform === "web";
  const size = screen && SIZES.find((s) => s.width === screen.width && s.height === screen.height)?.name;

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
                  <TabsTrigger key={a} value={a} className="h-6 px-2 text-xs">
                    {a}
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>
          )}
          {web && (
            <Select
              value={size ?? ""}
              disabled={studio.busy}
              onValueChange={(v) => {
                const s = SIZES.find((x) => x.name === v);
                if (s) studio.runAndAdd(forApp(studio, { window: { width: s.width, height: s.height } }));
              }}
            >
              <SelectTrigger
                aria-label="The page's size"
                title="Shows the page in another size, and adds that to the flow"
                className="h-7 w-auto px-1.5"
              >
                <SelectValue placeholder={screen ? `${screen.width} × ${screen.height}` : "Size"} />
              </SelectTrigger>
              <SelectContent align="end">
                {SIZES.map((s) => (
                  <SelectItem key={s.name} value={s.name}>
                    {s.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
          <Button
            variant={recording ? "destructive" : "outline"}
            size="xs"
            disabled={!studio.running}
            onClick={() => onRecording(!recording)}
            title={recording ? "Stop recording" : "Use the app here, and have what you do added as steps"}
          >
            <Circle className={cn("h-2.5 w-2.5", recording ? "animate-pulse fill-current" : "fill-rose-500 text-rose-500")} />
            {recording ? "Recording" : "Record"}
          </Button>
          <Button variant="ghost" size="icon" disabled={!studio.running} onClick={studio.look} title="Look again">
            <RefreshCw className={cn("h-3.5 w-3.5", studio.looking && "animate-spin")} />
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
        <div className="enter-strip flex shrink-0 items-center justify-between gap-2 border-b border-border bg-amber-500/10 px-3 py-1.5 text-xs text-amber-800 dark:text-amber-300">
          <span className="min-w-0 break-words">This is what the app last showed. {studio.stale}</span>
          <Button size="xs" variant="outline" disabled={studio.busy} onClick={studio.start}>
            Restart it
          </Button>
        </div>
      )}
      {pointing !== null && (
        <div className="enter-strip flex shrink-0 items-center justify-between gap-2 border-b border-border bg-indigo-500/10 px-3 py-1.5 text-xs">
          {pointing.cover ? `Click what the pictures of step ${pointing.step + 1} are to cover.` : `Click the element step ${pointing.step + 1} is for.`}
          <Button size="xs" variant="outline" onClick={() => studio.setPointing(null)}>
            Cancel
          </Button>
        </div>
      )}
      <div className="relative min-h-0 flex-1 bg-muted/40 p-3" onClick={() => onSelect(null)}>
        {screen && studio.busy && (
          <div className="enter-strip pointer-events-none absolute top-4 left-1/2 z-20 flex -translate-x-1/2 items-center gap-2 rounded-full border border-indigo-500/35 bg-background/90 px-3 py-1 text-xs font-medium text-indigo-700 shadow-md backdrop-blur dark:text-indigo-300">
            <Spinner className="h-3 w-3 text-indigo-500" />
            <span>{studio.starting ? "Starting app…" : studio.agentBusy ? "Agent working…" : "Running step…"}</span>
          </div>
        )}
        <div ref={room} className="flex h-full w-full items-start justify-center overflow-hidden">
          {screen && scale > 0 ? (
            <div
              className="enter-pop relative shrink-0 select-none overflow-hidden rounded-md bg-white shadow-lg ring-1 ring-border"
              style={{ width: screen.width * scale, height: screen.height * scale }}
              onClick={(e) => e.stopPropagation()}
              onPointerDown={(e) => {
                if (!recording || studio.busy || pointing !== null) return;
                const at = e.currentTarget.getBoundingClientRect();
                touch((e.clientX - at.left) / scale, (e.clientY - at.top) / scale);
              }}
              onWheel={(e) => wheel(e.deltaY)}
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
                  onClick={(e) => click(el, e.altKey)}
                />
              ))}
              {lastAim.current && (
                <div
                  aria-hidden="true"
                  data-on={aim !== null}
                  data-status={lastAim.current.status}
                  className="aim pointer-events-none absolute top-0 left-0 rounded-md"
                  style={{
                    transform: `translate(${lastAim.current.element.rect.x * scale - 3}px, ${lastAim.current.element.rect.y * scale - 3}px)`,
                    width: lastAim.current.element.rect.width * scale + 6,
                    height: lastAim.current.element.rect.height * scale + 6,
                  }}
                />
              )}
              {touched.map((t) => (
                <span
                  key={t.id}
                  aria-hidden="true"
                  className="ripple pointer-events-none absolute"
                  style={{ left: t.x * scale, top: t.y * scale }}
                  onAnimationEnd={() => setTouched((all) => all.filter((o) => o.id !== t.id))}
                />
              ))}
            </div>
          ) : (
            <Waiting studio={studio} />
          )}
        </div>
      </div>

      <div className="min-h-28 shrink-0 border-t border-border px-3 py-2.5">
        {studio.chooser ? (
          <div className="space-y-2">
            <div className="flex items-start justify-between gap-2">
              <div className="text-xs">
                <div className="font-semibold">The app asks for a file</div>
                <div className="text-muted-foreground">Name the one to give it. The step goes in the flow in place of the tap.</div>
              </div>
              <Button variant="ghost" size="icon" className="h-6 w-6 shrink-0" onClick={studio.leaveChooser} title="Close">
                <X className="h-3.5 w-3.5" />
              </Button>
            </div>
            <GivenForm
              asking={studio.chooser}
              busy={studio.busy}
              onRun={studio.runAndAdd}
              onAdd={(s) => (studio.add(s), studio.leaveChooser())}
              onClose={studio.leaveChooser}
            />
          </div>
        ) : selectedElement ? (
          <ElementSteps
            key={selectedElement.ref}
            element={selectedElement}
            busy={studio.busy}
            typing={recording}
            variables={Object.keys(studio.vars)}
            onSecret={(s, name, value) => (studio.typeSecret(s, name, value, () => onSecretSetup(name)), onSelect(null))}
            onClose={() => onSelect(null)}
            onRun={(s) => (studio.runAndAdd(s), onSelect(null))}
            onAdd={(s) => (studio.add(s), onSelect(null))}
          />
        ) : (
          <div className="line-clamp-3 font-mono text-xs text-muted-foreground">
            {hoveredElement
              ? describe(hoveredElement)
              : session.state === "running"
                ? recording
                  ? "Recording: click to tap, click a field to type, scroll, press Enter. Alt-click checks that something is there."
                  : "Click an element for the steps that fit it."
                : "The app is not running."}
          </div>
        )}
      </div>
    </Card>
  );
}

/** In the screen's place, when there is none: why, and what to do. */
function Waiting({ studio }: { studio: Studio }) {
  const { session, starting } = studio;
  const waiting = starting || session.state === "running";
  const elapsed = useElapsed(waiting, starting ? "starting" : session.state);
  const start = (
    <Button size="sm" disabled={studio.path === null || studio.busy} onClick={studio.start}>
      <Play className="h-3 w-3" /> Start the app
    </Button>
  );
  return (
    <div className="flex max-h-full max-w-sm flex-col items-center gap-3 overflow-y-auto pt-16 text-center text-xs text-muted-foreground">
      {starting ? (
        <>
          <Logo state="busy" className="mb-1 h-9 text-foreground" />
          <div className="font-medium text-foreground">
            Starting the app… <span className="font-mono text-muted-foreground tabular-nums">{elapsed}</span>
          </div>
          <div>Running its setup, then launching it. Check the log for progress.</div>
        </>
      ) : session.state === "running" ? (
        <>
          <Spinner className="h-5 w-5 text-indigo-500" />
          <div className="font-medium text-foreground">
            Looking at the screen… <span className="font-mono text-muted-foreground tabular-nums">{elapsed}</span>
          </div>
        </>
      ) : null}
      {!starting && session.state === "none" && (
        <>
          <div>Start the app to see its screen here. It starts with the open flow's setup; none of its steps run.</div>
          {start}
        </>
      )}
      {!starting && session.state === "ended" && (
        <>
          <div>The session was ended outside Studio, by `rehearse test` or `rehearse session stop`.</div>
          {start}
        </>
      )}
      {!starting && session.state === "failed" && (
        <>
          <div className="w-full whitespace-pre-wrap rounded-md border border-rose-500/25 bg-rose-500/10 p-2.5 text-left text-rose-700 dark:text-rose-300">
            <strong>The app did not start.</strong> {session.failure.message}
            {session.failure.said?.map((l, i) => (
              <div key={i} className="mt-1 break-words font-mono text-xs">
                it said: {l}
              </div>
            ))}
          </div>
          {start}
        </>
      )}
    </div>
  );
}
