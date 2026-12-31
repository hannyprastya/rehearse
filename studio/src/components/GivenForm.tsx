/** What a step has yet to be given: a field's text, a chooser's file, a variable's name. */
import { useState } from "react";
import { Play, Plus } from "lucide-react";
import type { FittingStep, Step } from "../api/types";
import { withArgument, writeStep } from "../flow/yaml";
import { asks, isGiven } from "../lib/fitting";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

interface Props {
  asking: FittingStep;
  hint?: string;
  busy: boolean;
  /** Takes the step, and adds it to the flow if it passes. */
  onRun: (step: Step) => void;
  onAdd: (step: Step) => void;
  onClose: () => void;
}

export function GivenForm({ asking, hint, busy, onRun, onAdd, onClose }: Props) {
  const [given, setGiven] = useState("");
  if (!asking.needs) return null;
  const ready = isGiven(asking.needs, given);
  const step = withArgument(asking.step, asking.needs, given);
  return (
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
          placeholder={asks(asking.needs, hint)}
          onKeyDown={(e) => e.key === "Escape" && onClose()}
        />
        <Button type="submit" size="sm" disabled={busy || !ready}>
          <Play className="h-3 w-3" /> Run and add
        </Button>
        <Button type="button" variant="outline" size="sm" disabled={!ready} onClick={() => onAdd(step)}>
          <Plus className="h-3 w-3" /> Only add
        </Button>
      </div>
      <div className="truncate text-xs text-muted-foreground">
        {asking.needs !== "to" ? <code className="font-mono">{writeStep(step)}</code> : <>The flow keeps it as typed.</>}
      </div>
    </form>
  );
}
