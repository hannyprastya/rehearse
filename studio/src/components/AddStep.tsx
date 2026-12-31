import { useState } from "react";
import { Play, Plus, X } from "lucide-react";
import type { Json, Step } from "../api/types";
import { writeStep } from "../flow/yaml";
import { SYSTEM, type Studio } from "../useStudio";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Label } from "./ui/label";
import { RadioGroup, RadioGroupItem } from "./ui/radio-group";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

interface Kind {
  name: string;
  /** What it asks for, if anything, and what that is to begin with. */
  asks?: string;
  first?: string;
  /** The answers there are, when they are few. */
  among?: string[];
  make: (given: string) => Step;
  only?: string[];
}

const KINDS: Kind[] = [
  { name: "Wait for words to show", asks: "The words", make: (text) => ({ see: { text } }) },
  { name: "Scroll until words show", asks: "The words", make: (text) => ({ scroll: { until: { text } } }) },
  { name: "Press a key", asks: "The key, such as enter or ctrl+a", first: "enter", make: (key) => ({ key }) },
  { name: "Type into the field in focus", asks: "The text", make: (type) => ({ type }) },
  { name: "Pause", asks: "How long, such as 2s", first: "2s", make: (wait) => ({ wait }) },
  { name: "Network", among: ["offline", "online"], make: (network) => ({ network }) },
  { name: "Take a screenshot", asks: "Its name", make: (screenshot) => ({ screenshot }) },
  { name: "Go back", only: ["android"], make: () => ({ back: null }) },
  { name: "Hide the keyboard", only: ["android", "ios"], make: () => ({ hideKeyboard: null }) },
  { name: "Dark mode", among: ["on", "off"], only: ["android", "ios", "windows"], make: (d) => ({ darkMode: d === "on" }) },
];

/** For the app looked at: named when there are several, or held in `system:` for the device's own screens. */
export function forApp(studio: Studio, step: Step): Step {
  if (studio.app === SYSTEM) return { system: step as { [k: string]: Json } };
  const several = studio.session.state === "running" && studio.session.apps.length > 1;
  return several ? { on: studio.app, ...step } : step;
}

/** Steps that are about no element on the screen: waiting, keys, the network, steps of a shared file. */
export function AddStep({ studio, onClose }: { studio: Studio; onClose: () => void }) {
  const platform = studio.session.state === "running" ? studio.session.platform : null;
  const shared: Kind[] = studio.shared
    .filter((f) => f !== studio.path)
    .map((file) => ({ name: `Shared steps: ${file}`, make: () => ({ flow: file }) }));
  const kinds = [...KINDS.filter((k) => !k.only || platform === null || k.only.includes(platform)), ...shared];
  const [at, setAt] = useState(0);
  const kind = kinds[Math.min(at, kinds.length - 1)];
  const [given, setGiven] = useState("");
  const ready = !kind.asks || given.trim() !== "";

  function make(): Step {
    const step = kind.make(kind.among ? given || kind.among[0] : given.trim());
    // These are the flow's, and no app's.
    return "flow" in step || "wait" in step ? step : forApp(studio, step);
  }

  function pick(i: number) {
    setAt(i);
    setGiven(kinds[i].first ?? kinds[i].among?.[0] ?? "");
  }

  return (
    <form
      className="enter-strip shrink-0 space-y-2 border-b border-border/60 bg-card p-2.5 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready && studio.running && !studio.busy) studio.runAndAdd(make());
      }}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <div className="flex items-center gap-2">
        <Select value={String(at)} onValueChange={(v) => pick(Number(v))}>
          <SelectTrigger aria-label="What the step does" className="h-7 min-w-0 flex-1 px-2">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {kinds.map((k, i) => (
              <SelectItem key={k.name} value={String(i)}>
                {k.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button type="button" variant="ghost" size="icon" className="h-6 w-6" title="Close" onClick={onClose}>
          <X className="h-3.5 w-3.5" />
        </Button>
      </div>
      {kind.asks && (
        <Input autoFocus className="h-7 text-xs" placeholder={kind.asks} value={given} onChange={(e) => setGiven(e.target.value)} />
      )}
      {kind.among && (
        <RadioGroup value={given || kind.among[0]} onValueChange={setGiven} className="flex gap-3">
          {kind.among.map((a) => (
            <Label key={a} className="flex cursor-pointer items-center gap-1.5 font-normal">
              <RadioGroupItem value={a} /> {a}
            </Label>
          ))}
        </RadioGroup>
      )}
      <div className="flex items-center justify-between gap-2">
        <code className="min-w-0 truncate font-mono text-muted-foreground">{ready && writeStep(make())}</code>
        <div className="flex shrink-0 gap-1.5">
          <Button type="submit" size="xs" disabled={!ready || !studio.running || studio.busy}>
            <Play className="h-2.5 w-2.5" /> Run and add
          </Button>
          <Button type="button" variant="outline" size="xs" disabled={!ready} onClick={() => studio.add(make())}>
            <Plus className="h-2.5 w-2.5" /> Only add
          </Button>
        </div>
      </div>
    </form>
  );
}
