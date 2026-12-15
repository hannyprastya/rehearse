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
  /** Takes a step that types a secret, which is kept under this name; none given, the one kept already. */
  onSecret: (step: Step, name: string, value: string) => void;
  /** The variables there are. */
  variables: string[];
  /** Asks for the text at once, for a field: in record mode a click on one is for typing. */
  typing?: boolean;
}

/** Whether a field is for something that should not be written in a flow: one that hides its text, or is named as such. */
function forSecret(e: ElementView): boolean {
  const named = [e.id, e.label, e.hint, e.t].some((w) => w && /pass(word|code)|kata ?sandi|secret|\botp\b|\bpin\b|token/i.test(w));
  return e.states.obscured === true || named;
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
export function ElementSteps({ element, busy, onClose, onRun, onAdd, onSecret, variables, typing }: Props) {
  const [asking, setAsking] = useState<FittingStep | null>(
    () => (typing && element.steps.find((f) => verb(f.step) === "setText")) || null,
  );
  /** A secret's own form, until the person says it is none. */
  const [plain, setPlain] = useState(false);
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
            <code className="break-all font-mono text-xs text-muted-foreground" title="How the flow will name it">
              {selectorText(element.selector)}
            </code>
          </div>
        </div>
        <Button variant="ghost" size="icon" className="h-6 w-6 shrink-0" onClick={onClose} title="Close">
          <X className="h-3.5 w-3.5" />
        </Button>
      </div>

      {asking && verb(asking.step) === "setText" && forSecret(element) && !plain ? (
        <SecretForm
          step={asking.step}
          variables={variables}
          busy={busy}
          onSecret={onSecret}
          onPlain={() => setPlain(true)}
          onClose={() => setAsking(null)}
        />
      ) : asking && step ? (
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
          <div className="truncate text-xs text-muted-foreground">
            {name ? (
              <code className="font-mono">{writeStep(step)}</code>
            ) : (
              <>
                The flow keeps it as typed.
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

/** What is typed here goes to the app and not into the flow, which holds only the variable's name. */
function SecretForm({
  step,
  variables,
  busy,
  onSecret,
  onPlain,
  onClose,
}: {
  step: Step;
  variables: string[];
  busy: boolean;
  onSecret: (step: Step, name: string, value: string) => void;
  onPlain: () => void;
  onClose: () => void;
}) {
  const [name, setName] = useState("password");
  const [value, setValue] = useState("");
  const there = variables.includes(name);
  const ready = /^[A-Za-z_][A-Za-z0-9_]*$/.test(name) && (value !== "" || there);
  return (
    <form
      className="space-y-1.5 text-xs"
      onSubmit={(e) => {
        e.preventDefault();
        if (ready && !busy) onSecret(withArgument(step, "to", `\${${name}}`), name, value);
      }}
      onKeyDown={(e) => e.key === "Escape" && onClose()}
    >
      <div className="flex items-center gap-1.5">
        <Input
          autoFocus
          type="password"
          autoComplete="off"
          className="h-7 flex-1 text-xs"
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={there ? `Leave empty to use the ${name} there is` : "The secret to type"}
        />
        <Input
          aria-label="Its name in the flow"
          title="Its name in the flow"
          list="studio-variables"
          className="h-7 w-32 font-mono text-xs"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <datalist id="studio-variables">
          {variables.map((v) => (
            <option key={v} value={v} />
          ))}
        </datalist>
        <Button type="submit" size="sm" disabled={busy || !ready}>
          <Play className="h-3 w-3" /> Run and add
        </Button>
      </div>
      <div className="text-muted-foreground">
        The flow gets only <code className="font-mono">{`\${${name}}`}</code>. What you type stays in Studio's memory.{" "}
        <Button type="button" variant="link" className="text-xs font-normal text-inherit" onClick={onPlain}>
          It's no secret
        </Button>
      </div>
    </form>
  );
}
