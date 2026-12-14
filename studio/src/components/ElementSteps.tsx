import { useState } from "react";
import { Play, Plus, X } from "lucide-react";
import type { ElementView, FittingStep, Step } from "../api/types";
import { verbOf, withArgument, writeStep } from "../flow/yaml";
import { describe, selectorText } from "./describe";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

interface Props {
  element: ElementView;
  busy: boolean;
  onClose: () => void;
  /** Takes the step, and adds it to the flow if it passes. */
  onRun: (step: Step) => void;
  onAdd: (step: Step) => void;
}

const WORDS: Record<string, string> = {
  setText: "Type into it",
  tap: "Tap",
  doubleTap: "Double tap",
  longPress: "Press long",
  see: "Check it is there",
  notSee: "Check it is gone",
  read: "Read it into a variable",
  scroll: "Scroll it down",
};

/** The verb a person means: the one inside, for a step on the device's own screens. */
function verb(s: Step): string {
  const v = verbOf(s);
  return v === "system" ? verbOf(s.system as Step) : v;
}

/** The steps that fit the element chosen on the screen. */
export function ElementSteps({ element, busy, onClose, onRun, onAdd }: Props) {
  const [asking, setAsking] = useState<FittingStep | null>(null);
  const [given, setGiven] = useState("");

  const name = asking?.needs === "as";
  const ready = !name || /^[A-Za-z_][A-Za-z0-9_]*$/.test(given);
  const step = asking?.needs ? withArgument(asking.step, asking.needs, given) : null;

  function pick(f: FittingStep) {
    if (f.needs) {
      setGiven("");
      return setAsking(f);
    }
    // It is on the screen now, so checking that it is gone can only be for later.
    if (verb(f.step) === "notSee") onAdd(f.step);
    else onRun(f.step);
  }

  return (
    <div className="space-y-2">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0 space-y-1">
          <div className="truncate text-xs font-semibold" title={describe(element)}>
            {element.label || element.value || element.hint || element.id || element.role}
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            <Badge variant="secondary">{element.role}</Badge>
            <code className="break-all font-mono text-[11px] text-muted-foreground" title="How the flow will name it">
              {selectorText(element.selector)}
            </code>
          </div>
        </div>
        <Button variant="ghost" size="icon" className="h-6 w-6 shrink-0" onClick={onClose} title="Close">
          <X className="h-3.5 w-3.5" />
        </Button>
      </div>

      {asking && step ? (
        <form
          className="space-y-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            if (ready && !busy) onRun(step);
          }}
        >
          <div className="flex items-center gap-1.5">
            <Input
              autoFocus
              className="h-7 text-xs"
              value={given}
              onChange={(e) => setGiven(e.target.value)}
              placeholder={name ? "The variable's name, such as total" : element.hint || "The text to type"}
              onKeyDown={(e) => e.key === "Escape" && setAsking(null)}
            />
            <Button type="submit" size="sm" disabled={busy || !ready}>
              <Play className="h-3 w-3" /> Run and add
            </Button>
            <Button type="button" variant="outline" size="sm" disabled={!ready} onClick={() => onAdd(step)}>
              <Plus className="h-3 w-3" /> Only add
            </Button>
          </div>
          <div className="truncate text-[11px] text-muted-foreground">
            {name ? (
              <code className="font-mono">{writeStep(step)}</code>
            ) : (
              <>
                The flow keeps it as typed. For a real password, type{" "}
                <code className="font-mono">{"${env.NAME}"}</code>, with NAME under the workspace's `env:`.
              </>
            )}
          </div>
        </form>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          {element.steps.map((f) => {
            const v = verb(f.step);
            const later = v === "notSee";
            return (
              <Button
                key={v}
                variant={v === "tap" || v === "setText" ? "default" : "outline"}
                size="xs"
                disabled={busy && !later}
                onClick={() => pick(f)}
                title={later ? `Adds ${writeStep(f.step)}, to follow the step that makes it go` : writeStep(f.step)}
              >
                {later ? <Plus className="h-2.5 w-2.5" /> : <Play className="h-2.5 w-2.5" />}
                {WORDS[v] ?? v}
                {f.needs && "…"}
              </Button>
            );
          })}
        </div>
      )}
    </div>
  );
}
