import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "./ui/button";
import { Input } from "./ui/input";

/** A dialog over the page, closed by Escape too. */
function Dialog({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement | null>(null);
  useEffect(() => {
    const d = ref.current;
    if (d && !d.open) d.showModal();
  }, []);
  return (
    <dialog
      ref={ref}
      onClose={onClose}
      className="m-auto w-[28rem] max-w-[92vw] rounded-xl border border-border bg-popover p-4 text-popover-foreground shadow-xl backdrop:bg-black/40"
    >
      <div className="mb-3 text-sm font-semibold">{title}</div>
      {children}
    </dialog>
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
        <label className="block space-y-1">
          <span>What it does</span>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Sign in with a PIN" />
        </label>
        <label className="block space-y-1">
          <span>Its file, in the workspace</span>
          <Input className="font-mono" value={file} onChange={(e) => setOwn(e.target.value)} />
          {taken && <span className="text-rose-600 dark:text-rose-400">That file exists already.</span>}
        </label>
        <div className="text-muted-foreground">It takes its apps, devices, setup and variables from {from}.</div>
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Create
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export function LeaveUnsaved({ path, onClose, onLeave }: { path: string; onClose: () => void; onLeave: () => void }) {
  return (
    <Dialog title="Leave without saving?" onClose={onClose}>
      <div className="mb-4 text-xs text-muted-foreground">What you changed in {path} will be lost.</div>
      <div className="flex justify-end gap-2">
        <Button variant="outline" autoFocus onClick={onClose}>
          Stay
        </Button>
        <Button variant="destructive" onClick={onLeave}>
          Leave
        </Button>
      </div>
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
        <label className="block space-y-1">
          <span>Its name</span>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="stg" />
          {there && <span className="text-xs text-rose-600 dark:text-rose-400">There is one of that name.</span>}
        </label>
        {own === null && (
          <fieldset className="space-y-1">
            <label className="flex cursor-pointer items-center gap-2">
              <input type="radio" checked={!asked} onChange={() => setAsked(false)} /> In rehearse.yaml, with the rest
            </label>
            <label className="flex cursor-pointer items-center gap-2">
              <input type="radio" checked={asked} onChange={() => setAsked(true)} /> In a file of its own, rehearse.
              {name || "name"}.yaml
            </label>
          </fieldset>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Continue
          </Button>
        </div>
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
      <div className="flex justify-end gap-2">
        <Button variant="outline" autoFocus onClick={onClose}>
          Stay
        </Button>
        <Button onClick={onSwitch}>Switch</Button>
      </div>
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
        <label className="block space-y-1">
          <span>What they do</span>
          <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="Sign in" />
        </label>
        <label className="block space-y-1">
          <span>Their file, in the workspace</span>
          <Input className="font-mono" value={file} onChange={(e) => setOwn(e.target.value)} />
          {there && <span className="text-xs text-rose-600 dark:text-rose-400">That file exists already.</span>}
        </label>
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            Share
          </Button>
        </div>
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
        <label className="block space-y-1">
          <span>Its file, in the workspace</span>
          <Input autoFocus className="font-mono" value={file} onChange={(e) => setFile(e.target.value)} />
          {there && <span className="text-xs text-rose-600 dark:text-rose-400">That file exists already.</span>}
        </label>
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!ready}>
            {button}
          </Button>
        </div>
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
      <div className="flex justify-end gap-2">
        <Button variant="outline" autoFocus onClick={onClose}>
          Keep it
        </Button>
        <Button variant="destructive" onClick={onDelete}>
          Delete
        </Button>
      </div>
    </Dialog>
  );
}
