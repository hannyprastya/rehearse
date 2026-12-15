import { useId, useState, type ReactNode } from "react";
import { Button } from "./ui/button";
import { DialogContent, DialogFooter, DialogTitle, Dialog as Shown } from "./ui/dialog";
import { Input } from "./ui/input";
import { Label } from "./ui/label";
import { RadioGroup, RadioGroupItem } from "./ui/radio-group";

/** A dialog over the page, closed by Escape too. */
export function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  return (
    <Shown open onOpenChange={(open) => !open && onClose()}>
      <DialogContent aria-describedby={undefined}>
        <DialogTitle className="pr-6 text-sm">{title}</DialogTitle>
        {children}
      </DialogContent>
    </Shown>
  );
}

/** A field with its label above it, and what is wrong with it below. */
export function Field({ label, wrong, children }: { label: string; wrong?: string | false; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <div className="space-y-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children(id)}
      {wrong && <div className="text-xs text-rose-600 dark:text-rose-400">{wrong}</div>}
    </div>
  );
}

/** A file's name for a flow's: `Sign in, then out` → `sign-in-then-out.yaml`. */
function fileFor(name: string): string {
  const slug = name
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "");
  return slug ? `${slug}.yaml` : "";
}

export function NewFlow({
  from,
  flows,
  onClose,
  onCreate,
}: {
  from: string;
  flows: string[];
  onClose: () => void;
  onCreate: (name: string, file: string) => void;
}) {
  const folder = from.includes("/") ? from.slice(0, from.lastIndexOf("/") + 1) : "";
  const [name, setName] = useState("");
  const [own, setOwn] = useState<string | null>(null);
  const file = own ?? folder + fileFor(name);
  const taken = flows.includes(file);
  const ready = name.trim() !== "" && /\.ya?ml$/.test(file) && !taken;
  return (
    <Dialog title="New flow" onClose={onClose}>
      <form
        className="space-y-3 text-xs"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready) onCreate(name.trim(), file);
        }}
      >
        <Field label="What it does">
          {(id) => <Input id={id} autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Sign in with a PIN" />}
        </Field>
        <Field label="Its file, in the workspace" wrong={taken && "That file exists already."}>
          {(id) => <Input id={id} className="font-mono" value={file} onChange={(e) => setOwn(e.target.value)} />}
        </Field>
        <div className="text-muted-foreground">It takes its apps, devices, setup and variables from {from}.</div>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Create
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}

export function LeaveUnsaved({ path, onClose, onLeave }: { path: string; onClose: () => void; onLeave: () => void }) {
  return (
    <Dialog title="Leave without saving?" onClose={onClose}>
      <div className="mb-4 text-xs text-muted-foreground">What you changed in {path} will be lost.</div>
      <DialogFooter>
        <Button variant="outline" autoFocus onClick={onClose}>
          Stay
        </Button>
        <Button variant="destructive" onClick={onLeave}>
          Leave
        </Button>
      </DialogFooter>
    </Dialog>
  );
}

export function NewEnvironment({
  taken,
  own,
  onClose,
  onCreate,
}: {
  taken: string[];
  /** Whether environments here have files of their own; `null` when there are none to go by. */
  own: boolean | null;
  onClose: () => void;
  onCreate: (name: string, own: boolean) => void;
}) {
  const [name, setName] = useState("");
  const [asked, setAsked] = useState(false);
  const there = taken.includes(name);
  const ready = /^[A-Za-z0-9_][A-Za-z0-9_-]*$/.test(name) && !there;
  return (
    <Dialog title="New environment" onClose={onClose}>
      <form
        className="space-y-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready) onCreate(name, own ?? asked);
        }}
      >
        <Field label="Its name" wrong={there && "There is one of that name."}>
          {(id) => <Input id={id} autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="stg" />}
        </Field>
        {own === null && (
          <RadioGroup value={asked ? "own" : "shared"} onValueChange={(v) => setAsked(v === "own")} aria-label="Where it is written">
            <Label className="flex cursor-pointer items-center gap-2 font-normal">
              <RadioGroupItem value="shared" /> In rehearse.yaml, with the rest
            </Label>
            <Label className="flex cursor-pointer items-center gap-2 font-normal">
              <RadioGroupItem value="own" /> In a file of its own, rehearse.{name || "name"}.yaml
            </Label>
          </RadioGroup>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Continue
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}

export function SwitchWhileRunning({ name, onClose, onSwitch }: { name: string; onClose: () => void; onSwitch: () => void }) {
  return (
    <Dialog title={`Switch to ${name} now?`} onClose={onClose}>
      <div className="mb-4 text-sm text-muted-foreground">
        Steps are running. They stop where they are, and the app starts again in {name}.
      </div>
      <DialogFooter>
        <Button variant="outline" autoFocus onClick={onClose}>
          Stay
        </Button>
        <Button onClick={onSwitch}>Switch</Button>
      </DialogFooter>
    </Dialog>
  );
}

/** Where steps taken out of a flow go: `flows/shared/sign-in.yaml`, beside the flow's own folder. */
export function ShareSteps({
  taken,
  beside,
  onClose,
  onShare,
}: {
  taken: string[];
  beside: string;
  onClose: () => void;
  onShare: (name: string, file: string) => void;
}) {
  const folder = beside.includes("/") ? beside.slice(0, beside.lastIndexOf("/") + 1) : "";
  const [name, setName] = useState("");
  const [own, setOwn] = useState<string | null>(null);
  const file = own ?? folder + fileFor(name);
  const there = taken.includes(file);
  const ready = name.trim() !== "" && /\.ya?ml$/.test(file) && !there;
  return (
    <Dialog title="Share these steps" onClose={onClose}>
      <form
        className="space-y-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready) onShare(name.trim(), file);
        }}
      >
        <div className="text-xs text-muted-foreground">
          They move to a file of their own. This flow calls it, and any other can: add it with “+ Step”.
        </div>
        <Field label="What they do">
          {(id) => <Input id={id} autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Sign in" />}
        </Field>
        <Field label="Their file, in the workspace" wrong={there && "That file exists already."}>
          {(id) => <Input id={id} className="font-mono" value={file} onChange={(e) => setOwn(e.target.value)} />}
        </Field>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Share
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}

/** Another path for the open file, or for a copy of it. */
export function FilePath({
  title,
  from,
  taken,
  button,
  onClose,
  onDone,
}: {
  title: string;
  from: string;
  taken: string[];
  button: string;
  onClose: () => void;
  onDone: (file: string) => void;
}) {
  const [file, setFile] = useState(from);
  const there = taken.includes(file) && file !== from;
  const ready = /\.ya?ml$/.test(file) && !taken.includes(file);
  return (
    <Dialog title={title} onClose={onClose}>
      <form
        className="space-y-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault();
          if (ready) onDone(file);
        }}
      >
        <Field label="Its file, in the workspace" wrong={there && "That file exists already."}>
          {(id) => <Input id={id} autoFocus className="font-mono" value={file} onChange={(e) => setFile(e.target.value)} />}
        </Field>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            {button}
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}

export function DeleteFlow({ path, onClose, onDelete }: { path: string; onClose: () => void; onDelete: () => void }) {
  return (
    <Dialog title={`Delete ${path}?`} onClose={onClose}>
      <div className="mb-4 text-sm text-muted-foreground">
        The file is deleted from the disk, and Studio can't bring it back. Its past runs stay.
      </div>
      <DialogFooter>
        <Button variant="outline" autoFocus onClick={onClose}>
          Keep it
        </Button>
        <Button variant="destructive" onClick={onDelete}>
          Delete
        </Button>
      </DialogFooter>
    </Dialog>
  );
}
