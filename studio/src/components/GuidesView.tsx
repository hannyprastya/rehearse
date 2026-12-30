import { useId, useRef, useState, type ReactNode } from "react";
import { Clapperboard, FolderOpen, PlayCircle, Save, Square, Undo2, X } from "lucide-react";
import type { Json, LookedStep, Says } from "../api/types";
import { captionsOf, goingOn, isMap, momentAt, plainWords, settled, withCaption, withWords, wordsFor, type Moment, type Scope } from "../lib/look";
import { cn } from "../lib/utils";
import type { GuidesEdit } from "../useGuides";
import type { Studio } from "../useStudio";
import { Dialog } from "./Dialogs";
import { GuidePreview } from "./GuidePreview";
import { Spinner } from "./ui/activity";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader } from "./ui/card";
import { Checkbox } from "./ui/checkbox";
import { DialogFooter } from "./ui/dialog";
import { Glide } from "./ui/glide";
import { Input } from "./ui/input";
import { Label } from "./ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

/** A select's own way to say nothing: a value it can't have empty. */
const UNSAID = "-";

type Choices = Array<[value: string, label: string]>;

const STYLES: Choices = [
  ["guide", "Guide: calm, for showing how"],
  ["promo", "Promo: lively, for showing off"],
];
const THEMES: Choices = [
  ["light", "Light"],
  ["dark", "Dark"],
];
const PLACES: Choices = [
  ["bottom", "Below"],
  ["top", "Above"],
  ["side", "Beside"],
  ["none", "None"],
];
const CAPTIONS: Choices = [
  ["bar", "White words on a dark bar"],
  ["title", "Larger words, no box"],
  ["lower", "Larger words, to the left"],
  ["card", "A card"],
];
const FRAMES: Choices = [
  ["phone", "A phone"],
  ["browser", "A browser"],
  ["window", "A window"],
  ["none", "None"],
];
const POINTERS: Choices = [
  ["finger", "A finger"],
  ["cursor", "A cursor"],
  ["none", "None"],
];
const SIZES: Choices = [
  ["720p", "720p"],
  ["1080p", "1080p"],
  ["1440p", "1440p"],
  ["2160p", "2160p (4K): slowest to draw"],
  ["square", "Square"],
  ["vertical", "Vertical, for phones"],
];
const RATES: Choices = [
  ["30", "30 a second"],
  ["60", "60 a second: smoother, slower to draw"],
];
const COLOURS = ["#4f46e5", "#2563eb", "#0891b2", "#059669", "#d97706", "#dc2626", "#db2777", "#111827"];

const words = (v: Json | undefined) => (typeof v === "string" || typeof v === "number" ? String(v) : undefined);
const colour = (v: Json | undefined) => (typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v) ? v : undefined);

/** A setting: its name, whose it is, and what changes it. */
function Row({ label, note, onClear, children }: { label: string; note?: string; onClear?: () => void; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className="space-y-1">
      <div className="flex h-5 items-center gap-1.5">
        <Label htmlFor={id} className="text-xs font-normal">
          {label}
        </Label>
        {note && <span className="truncate text-[0.6875rem] text-muted-foreground">{note}</span>}
        {onClear && (
          <Button type="button" variant="ghost" size="icon" className="ml-auto h-5 w-5" title="As it is with nothing said" onClick={onClear}>
            <X className="h-3 w-3" />
          </Button>
        )}
      </div>
      {children(id)}
    </div>
  );
}

/** `none` says what it is with nothing said, where that is none of the choices; `usual` which of them it is, where it is one. */
function Choose({ id, value, choices, none, usual, onChange }: { id: string; value?: string; choices: Choices; none?: string; usual?: string; onChange: (v: string | undefined) => void }) {
  // One the YAML has that is none of these, such as a style's folder, is there too.
  const all: Choices = value !== undefined && !choices.some(([v]) => v === value) ? [...choices, [value, value]] : choices;
  return (
    <Select value={value ?? usual ?? UNSAID} onValueChange={(v) => onChange(v === UNSAID ? undefined : v)}>
      <SelectTrigger id={id} className="h-7">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {none !== undefined && <SelectItem value={UNSAID}>{none}</SelectItem>}
        {all.map(([v, l]) => (
          <SelectItem key={v} value={v}>
            {l}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function Colour({ id, value, onChange }: { id: string; value?: string; onChange: (v: string) => void }) {
  return (
    <div className="flex items-center gap-1.5">
      <input
        id={id}
        type="color"
        value={value ?? COLOURS[0]}
        onChange={(e) => onChange(e.target.value)}
        className={cn("h-7 w-10 shrink-0 cursor-pointer rounded-md border border-input bg-card p-0.5", value === undefined && "opacity-40")}
      />
      {COLOURS.map((c) => (
        <button
          key={c}
          type="button"
          aria-label={c}
          title={c}
          onClick={() => onChange(c)}
          style={{ backgroundColor: c }}
          className={cn(
            "h-5 w-5 shrink-0 cursor-pointer rounded-full border border-border focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring",
            value?.toLowerCase() === c && "ring-2 ring-ring ring-offset-1 ring-offset-card",
          )}
        />
      ))}
    </div>
  );
}

/** Words, taken once the person is done with them: half a file's name is no file. */
function Words({ id, value, placeholder, onDone, disabled }: { id: string; value: string; placeholder?: string; onDone: (v: string) => void; disabled?: boolean }) {
  const [typed, setTyped] = useState<string | null>(null);
  const done = () => {
    if (typed !== null && typed.trim() !== value) onDone(typed.trim());
    setTyped(null);
  };
  return (
    <Input
      id={id}
      className="h-7"
      value={typed ?? value}
      placeholder={placeholder}
      disabled={disabled}
      onChange={(e) => setTyped(e.target.value)}
      onBlur={done}
      onKeyDown={(e) => e.key === "Enter" && done()}
    />
  );
}

function Slide({ id, value, at, from, to, by, unit, onChange, disabled }: { id: string; value?: number; at: number; from: number; to: number; by: number; unit: string; onChange: (v: number) => void; disabled?: boolean }) {
  return (
    <div className="flex items-center gap-2">
      <input
        id={id}
        type="range"
        min={from}
        max={to}
        step={by}
        value={value ?? at}
        disabled={disabled}
        onChange={(e) => onChange(Number(e.target.value))}
        className={cn("h-7 min-w-0 flex-1 cursor-pointer accent-indigo-500 disabled:cursor-not-allowed", value === undefined && "opacity-50")}
      />
      <span className="w-14 text-right text-xs tabular-nums text-muted-foreground">{value === undefined ? "as it is" : `${value}${unit}`}</span>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="space-y-2.5 border-b border-border px-3.5 py-3 last:border-b-0">
      <h4 className="text-[0.6875rem] font-semibold text-muted-foreground">{title}</h4>
      {children}
    </section>
  );
}

/** The guides there are, in the sidebar. */
export function GuidesSidebar({ guides, drawing }: { guides: GuidesEdit; drawing: string | null }) {
  const [to, setTo] = useState<string | null>(null);
  return (
    <div className="space-y-0.5">
      <div className="pl-2 text-xs font-medium text-muted-foreground">Videos</div>
      {guides.all?.length === 0 && (
        <div className="px-2 py-1 text-xs text-muted-foreground">None yet. Runs, Make a guide, as a video, makes one of each flow with `say:`.</div>
      )}
      <div className="relative">
        <Glide to="[data-on=true]" className="rounded-md bg-sidebar-accent" />
        {guides.all?.map((g) => (
          <button
            key={g.path}
            type="button"
            data-on={g.path === guides.chosen}
            onClick={() => (g.path === guides.chosen ? undefined : guides.dirty ? setTo(g.path) : guides.choose(g.path))}
            className="relative flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-[0.8125rem] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            <Clapperboard className="h-3.5 w-3.5 shrink-0 opacity-70" />
            <span className="min-w-0 flex-1 truncate" title={`guides/${g.path}`}>
              {g.title}
            </span>
            {g.path === drawing ? (
              <Spinner className="h-3 w-3 text-indigo-500" />
            ) : (
              <span className="shrink-0 text-[0.6875rem] text-muted-foreground">{g.locale}</span>
            )}
          </button>
        ))}
      </div>
      {to !== null && (
        <Dialog title="Leave this look?" onClose={() => setTo(null)}>
          <div className="mb-4 text-xs text-muted-foreground">What you changed is not saved, and will be lost.</div>
          <DialogFooter>
            <Button variant="outline" autoFocus onClick={() => setTo(null)}>
              Stay
            </Button>
            <Button
              variant="destructive"
              onClick={() => {
                guides.undo();
                guides.choose(to);
                setTo(null);
              }}
            >
              Leave
            </Button>
          </DialogFooter>
        </Dialog>
      )}
    </div>
  );
}

/** A finished video guide, as it looks and as it could: each change is seen at once, and drawn when asked. */
export function GuidesView({ guides, studio }: { guides: GuidesEdit; studio: Studio }) {
  const { guide, looked, problem, held } = guides;
  const at = useRef<Moment | null>(null);
  const [moment, setMoment] = useState<number | null>(null);
  const [part, setPart] = useState<"look" | "step">("look");
  const [seek, setSeek] = useState<{ at: number } | null>(null);
  const step = looked?.steps.find((s) => s.n === moment) ?? null;
  const from = looked ? goingOn(looked.steps, looked.seconds, at.current) : 0;
  const { drawing } = studio;
  const busy = drawing?.running === true;

  if (guides.all !== null && guides.all.length === 0) {
    return (
      <main className="enter flex min-h-0 flex-1 items-center justify-center p-6 text-center text-sm">
        <div className="max-w-md space-y-2">
          <div className="font-semibold">No video guides yet</div>
          <div className="text-muted-foreground">
            On the Runs page, Make a guide, as a video, makes one of each flow that passes and has steps with `say:`. How it looks is
            chosen here, without running the flow again.
          </div>
        </div>
      </main>
    );
  }
  return (
    <main className="enter flex min-h-0 flex-1 gap-2 p-3">
      <div className="flex min-w-0 flex-1 flex-col gap-2">
        <div className="flex shrink-0 items-center gap-2 text-xs">
          <span className="truncate font-medium">{guide?.title}</span>
          {looked && (
            <span className="shrink-0 text-muted-foreground tabular-nums">
              {looked.width}×{looked.height}, {Math.round(looked.seconds)} s
            </span>
          )}
          <div className="ml-auto flex shrink-0 items-center gap-1.5">
            {guides.dirty && (
              <Button size="sm" variant="ghost" onClick={guides.undo} title="Back to what is saved">
                <Undo2 className="h-3 w-3" /> Undo
              </Button>
            )}
            {guide?.video && !busy && (
              <Button size="sm" variant="outline" onClick={() => void studio.client.show(null, `${guide.path}/guide.mp4`).catch(studio.fail)} title="The video as it was last drawn, in this machine's player">
                <PlayCircle className="h-3 w-3" /> Open the video
              </Button>
            )}
            <Button size="sm" variant="outline" disabled={!guides.dirty || !guides.ready} onClick={guides.save} title={`Writes it in ${guides.changed.join(" and ") || "the YAML"}: the guide's next run has it too`}>
              <Save className="h-3 w-3" /> Save
            </Button>
            {busy ? (
              <Button size="sm" variant="destructive" onClick={guides.stop} title="The video there was stays">
                <Square className="h-3 w-3" /> Stop drawing
              </Button>
            ) : (
              <Button size="sm" disabled={!guides.ready} onClick={guides.draw} title="Saves, and draws the video again from the guide's pictures, with no app run: rehearse guide --render">
                <Clapperboard className="h-3 w-3" /> {guides.dirty ? "Save and draw the video" : "Draw the video"}
              </Button>
            )}
          </div>
        </div>
        {held.length > 0 && (
          <div role="alert" className="shrink-0 rounded-md bg-amber-500/10 px-3 py-1.5 text-xs text-amber-800 dark:text-amber-300">
            {held.join(" and ")} {held.length > 1 ? "have" : "has"} changes not saved elsewhere in Studio: save or undo those first.
          </div>
        )}
        {problem && (
          <div role="alert" className="shrink-0 whitespace-pre-wrap rounded-md bg-rose-500/10 px-3 py-1.5 text-xs text-rose-800 dark:text-rose-200">
            {problem}
          </div>
        )}
        {looked && guide ? (
          <GuidePreview
            key={guide.path}
            page={looked.page}
            from={from}
            seek={seek}
            title={`${guide.title}, as it would look`}
            onShown={(t) => {
              at.current = momentAt(looked.steps, t);
              setMoment(at.current.n);
            }}
          />
        ) : (
          <div className="flex min-h-0 flex-1 items-center justify-center rounded-xl border border-border text-muted-foreground">
            {!problem && <Spinner className="h-4 w-4" />}
          </div>
        )}
        {drawing && <DrawingNow studio={studio} />}
        {looked && (
          <div className="flex max-h-28 shrink-0 flex-wrap gap-1 overflow-y-auto">
            {looked.steps.map((s) => (
              <Button
                key={s.n}
                size="xs"
                variant={s.n === moment ? "secondary" : "ghost"}
                className="max-w-64 justify-start"
                onClick={() => setSeek({ at: s.at })}
                title={s.words}
              >
                <span className="tabular-nums text-muted-foreground">{s.n}</span> <span className="truncate">{s.words}</span>
              </Button>
            ))}
          </div>
        )}
      </div>
      <Card className="flex w-80 shrink-0 flex-col overflow-hidden">
        <CardHeader>
          <Tabs value={part} onValueChange={(v) => setPart(v as "look" | "step")} className="w-full">
            <TabsList className="w-full">
              <TabsTrigger value="look" className="flex-1">
                Look
              </TabsTrigger>
              <TabsTrigger value="step" className="flex-1">
                {step ? `Step ${step.n}` : "Step"}
              </TabsTrigger>
            </TabsList>
          </Tabs>
        </CardHeader>
        <div className="min-h-0 flex-1 overflow-y-auto">
          {looked && guide && part === "step" && <ThisStep guides={guides} step={step} locale={guide.locale} />}
          {looked && guide && part === "look" && (
            <>
              <Group title="Chosen for">
                <Tabs value={guides.scope} onValueChange={(v) => guides.setScope(v as Scope)}>
                  <TabsList className="w-full">
                    <TabsTrigger value="flow" className="flex-1">
                      This guide
                    </TabsTrigger>
                    <TabsTrigger value="workspace" className="flex-1">
                      Every guide
                    </TabsTrigger>
                  </TabsList>
                </Tabs>
                <div className="text-xs text-muted-foreground">
                  {guides.scope === "flow" ? `Written in ${guide.file}. What it leaves out is as every guide has it.` : "Written in the workspace's own file. A guide that says otherwise keeps its own."}
                </div>
              </Group>
              <Look guides={guides} locale={guide.locale} />
            </>
          )}
        </div>
      </Card>
    </main>
  );
}

/** A video being drawn, line by line, or how it ended. */
function DrawingNow({ studio }: { studio: Studio }) {
  const { drawing } = studio;
  if (!drawing) return null;
  const last = drawing.lines.at(-1);
  const wrong = drawing.lines.filter((l) => l.wrong);
  return (
    <div className="flex shrink-0 items-start gap-2 rounded-xl border border-border bg-card px-3 py-2 text-xs shadow-xs">
      {drawing.running && <Spinner className="mt-0.5 h-3 w-3 shrink-0 text-indigo-500" />}
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="break-words">
          {drawing.running
            ? `Drawing guides/${drawing.guide}. ${last?.text ?? ""}`
            : drawing.end === "done"
              ? (last?.text ?? "Drawn.")
              : drawing.end === "stopped"
                ? "Stopped. The video is the one there was."
                : `No video of guides/${drawing.guide} was made.`}
        </div>
        {!drawing.running &&
          wrong.map((l, i) => (
            <div key={i} className="break-words text-rose-700 dark:text-rose-300">
              {l.text}
            </div>
          ))}
      </div>
      {!drawing.running && (
        <>
          {drawing.end === "done" && (
            <Button size="xs" variant="outline" onClick={() => void studio.client.show(null, `${drawing.guide}/guide.mp4`).catch(studio.fail)}>
              <FolderOpen className="h-3 w-3" /> Open
            </Button>
          )}
          <Button variant="ghost" size="icon" className="h-5 w-5 shrink-0" onClick={studio.dismissDrawing} title="Dismiss">
            <X className="h-3.5 w-3.5" />
          </Button>
        </>
      )}
    </div>
  );
}

/** How the step on screen is shown: its flow's `show:`. */
function ThisStep({ guides, step, locale }: { guides: GuidesEdit; step: LookedStep | null; locale: string }) {
  if (!step) {
    return (
      <Group title="No step is shown">
        <div className="text-xs text-muted-foreground">Go to a step, under the preview, to change how it is shown.</div>
      </Group>
    );
  }
  const { step: n } = step;
  if (n === null) {
    return (
      <Group title={`Step ${step.n}`}>
        <div className="text-xs text-muted-foreground">
          It is in a steps file or inside another step, or its flow has changed since the guide was made: its `show:` is set in the YAML,
          and seen once the guide is made again.
        </div>
      </Group>
    );
  }
  const show = guides.said.shows[n] ?? {};
  const set = (name: string, v: Json | undefined) => guides.show(n, name, v);
  const zoom = show.zoom === false ? 1 : typeof show.zoom === "number" ? show.zoom : undefined;
  const hold = typeof show.hold === "string" ? Number(/^([\d.]+)s$/.exec(show.hold)?.[1] ?? NaN) : NaN;
  const blur = Array.isArray(show.blur) ? show.blur : [];
  const asIs = plainWords(show.callout, locale);
  return (
    <Group title={`Step ${step.n}: ${step.words}`}>
      {!step.element && <div className="text-xs text-muted-foreground">It touches no element, so there is nothing to go close to or to point at.</div>}
      <Row label="How close" onClear={show.zoom !== undefined ? () => set("zoom", undefined) : undefined}>
        {(id) => <Slide id={id} value={zoom} at={1.4} from={1} to={3} by={0.1} unit="×" disabled={!step.element} onChange={(v) => set("zoom", v === 1 ? false : v)} />}
      </Row>
      <Row label="Words beside it" note={asIs ? undefined : "filled in by the run: change them in the YAML"} onClear={show.callout !== undefined ? () => set("callout", undefined) : undefined}>
        {(id) => (
          <Words
            id={id}
            value={asIs ? wordsFor(show.callout, locale) : ""}
            placeholder="Takes card or cash"
            disabled={!step.element || !asIs}
            onDone={(v) => set("callout", withWords(show.callout, locale, v))}
          />
        )}
      </Row>
      <Label className="flex cursor-pointer items-center gap-2 text-xs font-normal">
        <Checkbox checked={show.dim === true} disabled={!step.element} onCheckedChange={(c) => set("dim", c === true ? true : undefined)} />
        Darken all but what it touches
      </Label>
      <Row label="Then hold" onClear={show.hold !== undefined ? () => set("hold", undefined) : undefined}>
        {(id) => <Slide id={id} value={Number.isNaN(hold) ? undefined : hold} at={0.8} from={0.5} to={10} by={0.5} unit=" s" onChange={(v) => set("hold", `${v}s`)} />}
      </Row>
      <div className="space-y-1 text-xs">
        <div className="text-muted-foreground">
          {blur.length > 0
            ? "Covered in every picture taken from now on. What you still see above is in the pictures there are: make the guide again before you share it."
            : "To cover something in its pictures, use Cover in guides on the step in Flows, and make the guide again."}
        </div>
        {blur.map((s, i) => (
          <Badge key={i} variant="outline" className="max-w-full truncate font-mono font-normal">
            {isMap(s) ? Object.entries(s).map(([k, v]) => `${k}: ${typeof v === "object" ? JSON.stringify(v) : v}`).join(", ") : String(s)}
          </Badge>
        ))}
      </div>
    </Group>
  );
}

/** `guide:`'s settings, for this guide or for every one. */
function Look({ guides, locale }: { guides: GuidesEdit; locale: string }) {
  const { scope, set } = guides;
  const { own, ours } = guides.said;
  const here: Says = scope === "flow" ? own : ours;
  /** What a setting comes to where it is being set, and what is said of whose it is. */
  const of = (name: string) => {
    const { value, by } = scope === "flow" ? settled(name, own, ours) : { value: ours[name], by: ours[name] === undefined ? null : ("workspace" as const) };
    const note =
      scope === "flow" ? (by === "workspace" ? "as every guide" : undefined) : own[name] !== undefined ? "this guide has its own" : undefined;
    return { value, note, onClear: here[name] !== undefined ? () => set(name, undefined) : undefined };
  };
  const pick = (name: string, label: string, choices: Choices, unsaid: { none: string } | { usual: string }, to: (v: string) => Json = (v) => v) => {
    const { value, note, onClear } = of(name);
    const said = value === "auto" ? undefined : words(value);
    return (
      <Row label={label} note={note} onClear={onClear}>
        {(id) => <Choose id={id} value={said} choices={choices} {...unsaid} onChange={(v) => set(name, v === undefined ? undefined : to(v))} />}
      </Row>
    );
  };
  const caption = (name: string) => {
    const [mine, theirs] = [captionsOf(own)[name], captionsOf(ours)[name]];
    const value = scope === "flow" ? (mine ?? theirs) : theirs;
    const note = scope === "flow" ? (mine === undefined && theirs !== undefined ? "as every guide" : undefined) : mine !== undefined ? "this guide has its own" : undefined;
    const change = (v: Json | undefined) => set("captions", withCaption(here, name, v));
    return { value: value === "auto" ? undefined : value, note, change, onClear: captionsOf(here)[name] !== undefined ? () => change(undefined) : undefined };
  };
  const card = (name: string, label: string) => {
    const { value, note } = of(name);
    return (
      <Label className="flex cursor-pointer items-center gap-2 text-xs font-normal">
        <Checkbox checked={value !== false} onCheckedChange={(c) => set(name, c === true ? (scope === "flow" && ours[name] === false ? true : undefined) : false)} />
        {label}
        {note && <span className="text-[0.6875rem] text-muted-foreground">{note}</span>}
      </Label>
    );
  };
  const text = (name: string, label: string, placeholder: string) => {
    const { value, note, onClear } = of(name);
    return (
      <Row label={label} note={note} onClear={onClear}>
        {(id) => <Words id={id} value={words(value) ?? ""} placeholder={placeholder} onDone={(v) => set(name, v || undefined)} />}
      </Row>
    );
  };
  /** What says that this has none: with nothing said, it would have every guide's. */
  const none = (name: string) => (scope === "flow" && ours[name] !== undefined && ours[name] !== false ? false : undefined);
  const [accent, background, done, pace, music, voice] = ["accent", "background", "done", "pace", "music", "voice"].map(of);
  const [place, style, size, count] = ["at", "style", "size", "count"].map(caption);
  const bed = typeof music.value === "object" && music.value !== null && !Array.isArray(music.value) ? music.value : null;
  const speaker = typeof voice.value === "object" && voice.value !== null && !Array.isArray(voice.value) ? (words(voice.value.provider) ?? "elevenlabs") : undefined;
  const backdrop = words(background.value);

  return (
    <>
      <Group title="Design">
        {pick("style", "Style", STYLES, { usual: "guide" })}
        {pick("theme", "Theme", THEMES, { none: "The style's own" })}
        <Row label="Colour" note={accent.note} onClear={accent.onClear}>
          {(id) => <Colour id={id} value={colour(accent.value)} onChange={(v) => set("accent", v)} />}
        </Row>
        <Row label="Behind it all" note={background.note} onClear={background.onClear}>
          {(id) => (
            <div className="space-y-1.5">
              <Colour id={id} value={colour(backdrop)} onChange={(v) => set("background", v)} />
              <Words id={`${id}-file`} value={backdrop && !colour(backdrop) ? backdrop : ""} placeholder="Or a picture: images/backdrop.png" onDone={(v) => set("background", v || undefined)} />
            </div>
          )}
        </Row>
        {text("font", "Font", "The system's")}
        {pick("frame", "Around the screen", FRAMES, { none: "As the screen's shape has it" })}
        {pick("pointer", "What touches", POINTERS, { none: "As the screen's shape has it" })}
      </Group>
      <Group title="Words">
        <Row label="Where" note={place.note} onClear={place.onClear}>
          {(id) => <Choose id={id} value={words(place.value)} choices={PLACES} none="Beside a phone, else below" onChange={place.change} />}
        </Row>
        <Row label="How" note={style.note} onClear={style.onClear}>
          {(id) => <Choose id={id} value={words(style.value)} choices={CAPTIONS} none="The style's own" onChange={style.change} />}
        </Row>
        <Row label="How large" note={size.note} onClear={size.onClear}>
          {(id) => <Slide id={id} value={typeof size.value === "number" ? size.value : undefined} at={1} from={0.6} to={1.6} by={0.1} unit="×" onChange={size.change} />}
        </Row>
        <Label className="flex cursor-pointer items-center gap-2 text-xs font-normal">
          <Checkbox checked={count.value !== false} onCheckedChange={(c) => count.change(c === true ? undefined : false)} />
          The step's number, where the style has one
        </Label>
      </Group>
      <Group title="Opening and end">
        {card("titleCard", "A title card")}
        {text("logo", "Its logo", "images/logo.png")}
        {card("endCard", "An end card")}
        <Row label="Its words" note={done.note} onClear={done.onClear}>
          {(id) => <Words id={id} value={wordsFor(done.value, locale)} placeholder="Done" onDone={(v) => set("done", withWords(here.done ?? done.value, locale, v))} />}
        </Row>
      </Group>
      <Group title="Sound, heard once the video is drawn">
        <Row label="Music" note={music.note} onClear={music.onClear}>
          {(id) => <Words id={id} value={words(bed?.file) ?? ""} placeholder={music.value === false ? "Off" : "A file: audio/bed.mp3"} onDone={(v) => set("music", v ? { ...bed, file: v } : none("music"))} />}
        </Row>
        {bed && (
          <Row label="How loud">
            {(id) => <Slide id={id} value={typeof bed.volume === "number" ? bed.volume : undefined} at={0.25} from={0} to={1} by={0.05} unit="" onChange={(v) => set("music", { ...bed, volume: v })} />}
          </Row>
        )}
        <Row label="A voice" note={voice.note} onClear={voice.onClear}>
          {(id) => (
            <Choose
              id={id}
              value={speaker}
              choices={[["system", "This machine's own: nothing sent"], ...(speaker && speaker !== "system" ? ([[speaker, `${speaker}, as the YAML has it`]] as Choices) : [])]}
              none={voice.value === false ? "Off" : "None"}
              onChange={(v) => v !== speaker && set("voice", v === "system" ? { provider: "system" } : none("voice"))}
            />
          )}
        </Row>
      </Group>
      <Group title="The video">
        {pick("size", "Size", SIZES, { usual: "1080p" })}
        {pick("fps", "Pictures", RATES, { usual: "30" }, Number)}
        <Row label="Each step lasts" note={pace.note} onClear={pace.onClear}>
          {(id) => <Slide id={id} value={typeof pace.value === "number" ? pace.value : undefined} at={4} from={1} to={15} by={0.5} unit=" s" onChange={(v) => set("pace", v)} />}
        </Row>
      </Group>
    </>
  );
}
