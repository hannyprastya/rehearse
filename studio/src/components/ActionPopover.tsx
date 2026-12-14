import { useState } from "react";
import { Play, Plus, X } from "lucide-react";
import type { ElementView, SuggestedStep } from "../api/types";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

interface Props {
  element: ElementView;
  running: boolean;
  onClose: () => void;
  onExecute: (yaml: string, mode: "run" | "insert") => void;
}

export function ActionPopover({ element, running, onClose, onExecute }: Props) {
  const [activeInputStep, setActiveInputStep] = useState<SuggestedStep | null>(null);
  const [inputValue, setInputValue] = useState("");

  function handlePick(step: SuggestedStep, mode: "run" | "insert") {
    if (step.needsInput) {
      setActiveInputStep(step);
      setInputValue(step.needsInput.defaultValue ?? "");
      return;
    }
    onExecute(step.yaml, mode);
  }

  function submitWithInput(mode: "run" | "insert") {
    if (!activeInputStep || !activeInputStep.needsInput) return;
    const field = activeInputStep.needsInput.field;
    let yaml = activeInputStep.yaml;
    if (field === "to") {
      yaml = yaml.replace(/to:\s*"[^"]*"/, `to: ${JSON.stringify(inputValue)}`);
    } else if (field === "as") {
      yaml = yaml.replace(/as:\s*[a-zA-Z0-9_]+/, `as: ${inputValue || "value"}`);
    }
    setActiveInputStep(null);
    onExecute(yaml, mode);
  }

  return (
    <div className="absolute inset-x-3 bottom-3 z-20 rounded-xl border border-border bg-popover p-3 text-popover-foreground shadow-lg">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0 space-y-1.5">
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="text-xs font-semibold truncate">{element.label || element.role}</span>
            <Badge variant="outline" className="font-mono text-[10px]">
              {element.ref}
            </Badge>
            <Badge variant="secondary" className="text-[10px]">
              {element.role}
            </Badge>
          </div>
          <div className="inline-block rounded-md border border-border bg-muted px-2 py-0.5 font-mono text-[11px] text-foreground">
            {element.selectorSummary}
          </div>
        </div>
        <Button variant="ghost" size="icon" className="h-6 w-6 shrink-0" onClick={onClose} title="Close">
          <X className="h-3.5 w-3.5" />
        </Button>
      </div>

      {activeInputStep ? (
        <div className="mt-2.5 space-y-1.5">
          <div className="text-[11px] text-muted-foreground">
            {activeInputStep.label} (<span className="font-mono">{activeInputStep.needsInput?.field}:</span>)
          </div>
          <div className="flex items-center gap-1.5">
            <Input
              autoFocus
              className="h-7 font-mono text-xs"
              value={inputValue}
              onChange={(e) => setInputValue(e.target.value)}
              placeholder={activeInputStep.needsInput?.placeholder}
              onKeyDown={(e) => {
                if (e.key === "Enter") submitWithInput("run");
                if (e.key === "Escape") setActiveInputStep(null);
              }}
            />
            <Button size="sm" disabled={running} onClick={() => submitWithInput("run")}>
              <Play className="h-3 w-3" /> Run
            </Button>
            <Button variant="outline" size="sm" onClick={() => submitWithInput("insert")}>
              <Plus className="h-3 w-3" /> Insert
            </Button>
          </div>
        </div>
      ) : (
        <div className="mt-2.5 flex flex-wrap gap-1.5">
          {element.suggestedSteps.map((step) => (
            <Button
              key={step.verb}
              variant={step.verb === "tap" || step.verb === "setText" ? "default" : "outline"}
              size="xs"
              disabled={running}
              onClick={() => handlePick(step, "run")}
              title={step.yaml}
            >
              <Play className="h-2.5 w-2.5" />
              {step.label}
            </Button>
          ))}
        </div>
      )}
    </div>
  );
}
