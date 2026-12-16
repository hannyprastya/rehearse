import { useEffect, useState } from "react";
import type { GuideChoice, GuideFormat, RunChoices } from "../api/types";
import { KEPT, PLATFORMS, pairsOf, readChoices, tagsOf } from "../lib/choices";
import { Dialog, Field } from "./Dialogs";
import { Button } from "./ui/button";
import { Checkbox } from "./ui/checkbox";
import { DialogFooter } from "./ui/dialog";
import { Input } from "./ui/input";
import { Label } from "./ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

/** The run options chosen, kept in this browser for this Studio. */
export function useRunChoices(): [RunChoices, (c: RunChoices) => void] {
  const [choices, setChoices] = useState<RunChoices>(() => readChoices(localStorage.getItem(KEPT)));
  return [
    choices,
    (c) => {
      localStorage.setItem(KEPT, JSON.stringify(c));
      setChoices(c);
    },
  ];
}

const AS_WORKSPACE = "workspace";

/** The devices a run can be told of: the names flows and plans give them, and those attached. */
export interface DeviceChoice {
  names: string[];
  attached: () => Promise<string[]>;
}

/** `rehearse test`'s options, for the runs started here. */
export function RunOptions({
  choices,
  onSave,
  onClose,
  devices,
}: {
  choices: RunChoices;
  onSave: (c: RunChoices) => void;
  onClose: () => void;
  devices?: DeviceChoice;
}) {
  const [video, setVideo] = useState(choices.video ?? false);
  const [noAi, setNoAi] = useState(choices.noAi ?? false);
  const [screenshots, setScreenshots] = useState<string>(choices.screenshots ?? AS_WORKSPACE);
  const [retries, setRetries] = useState<string>(
    choices.retries === undefined ? AS_WORKSPACE : String(choices.retries),
  );
  const [include, setInclude] = useState((choices.includeTags ?? []).join(", "));
  const [exclude, setExclude] = useState((choices.excludeTags ?? []).join(", "));
  const [seed, setSeed] = useState(choices.seed ?? "");
  const seedWrong = seed.trim() !== "" && !/^\d+$/.test(seed.trim()) && "A seed is a whole number.";
  const [vars, setVars] = useState((choices.vars ?? []).join("\n"));
  const varsRead = pairsOf(vars);
  const [platform, setPlatform] = useState<string>(choices.platform ?? AS_WORKSPACE);
  const [picked, setPicked] = useState<Record<string, string>>(() =>
    Object.fromEntries((choices.devices ?? []).map((d) => d.split("=", 2) as [string, string])),
  );
  const [attached, setAttached] = useState<string[]>([]);
  // Asked once as the dialog opens, when there is a device to pick: the object itself is new each render.
  const names = devices?.names.join("\n") ?? "";
  const ask = devices?.attached;
  useEffect(() => {
    if (names !== "" && ask) void ask().then(setAttached, () => setAttached([]));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [names]);

  const made = (): RunChoices => {
    const c: RunChoices = {};
    if (video) c.video = true;
    if (noAi) c.noAi = true;
    if (screenshots !== AS_WORKSPACE) c.screenshots = screenshots as RunChoices["screenshots"];
    if (retries !== AS_WORKSPACE) c.retries = Number(retries);
    if (tagsOf(include).length) c.includeTags = tagsOf(include);
    if (tagsOf(exclude).length) c.excludeTags = tagsOf(exclude);
    if (seed.trim()) c.seed = seed.trim();
    if (varsRead.pairs.length) c.vars = varsRead.pairs;
    if (platform !== AS_WORKSPACE) c.platform = platform;
    const chosen = Object.entries(picked).filter(([, s]) => s && s !== AS_WORKSPACE);
    if (chosen.length) c.devices = chosen.map(([n, s]) => `${n}=${s}`);
    return c;
  };

  return (
    <Dialog title="Run options" onClose={onClose}>
      <form
        className="space-y-3 text-xs"
        onSubmit={(e) => {
          e.preventDefault();
          if (seedWrong || varsRead.wrong) return;
          onSave(made());
        }}
      >
        <div className="text-muted-foreground">
          For the flows and plans run from here, over what the workspace says. As `rehearse test`'s options.
        </div>
        <Label className="flex cursor-pointer items-start gap-2 font-normal">
          <Checkbox checked={video} onCheckedChange={(c) => setVideo(c === true)} className="mt-0.5" />
          <span>
            Record a video of each flow
            <span className="block text-muted-foreground">On Android, iOS and Windows: History plays it.</span>
          </span>
        </Label>
        <Label className="flex cursor-pointer items-start gap-2 font-normal">
          <Checkbox checked={noAi} onCheckedChange={(c) => setNoAi(c === true)} className="mt-0.5" />
          <span>
            Skip `ai:` steps
            <span className="block text-muted-foreground">Nothing goes to a model, so a run replays exactly.</span>
          </span>
        </Label>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Screenshots">
            {(id) => (
              <Select value={screenshots} onValueChange={setScreenshots}>
                <SelectTrigger id={id} className="h-8">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={AS_WORKSPACE}>As the workspace says</SelectItem>
                  <SelectItem value="all">Every step</SelectItem>
                  <SelectItem value="failures">Only failures</SelectItem>
                  <SelectItem value="none">None</SelectItem>
                </SelectContent>
              </Select>
            )}
          </Field>
          <Field label="A failed flow runs again">
            {(id) => (
              <Select value={retries} onValueChange={setRetries}>
                <SelectTrigger id={id} className="h-8">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={AS_WORKSPACE}>As the workspace says</SelectItem>
                  <SelectItem value="0">Never</SelectItem>
                  <SelectItem value="1">Once</SelectItem>
                  <SelectItem value="2">Twice</SelectItem>
                  <SelectItem value="3">3 times</SelectItem>
                </SelectContent>
              </Select>
            )}
          </Field>
          <Field label="Only flows tagged">
            {(id) => (
              <Input id={id} value={include} onChange={(e) => setInclude(e.target.value)} placeholder="smoke, login" />
            )}
          </Field>
          <Field label="No flows tagged">
            {(id) => <Input id={id} value={exclude} onChange={(e) => setExclude(e.target.value)} placeholder="slow" />}
          </Field>
        </div>
        <Field label="Seed, for `random.*` in scripts" wrong={seedWrong}>
          {(id) => (
            <Input
              id={id}
              className="font-mono"
              inputMode="numeric"
              value={seed}
              onChange={(e) => setSeed(e.target.value)}
              placeholder="A fresh one each run"
            />
          )}
        </Field>
        <Field
          label="Variables for these runs, name=value, a line each"
          wrong={varsRead.wrong ?? undefined}
        >
          {(id) => (
            <textarea
              id={id}
              rows={2}
              value={vars}
              onChange={(e) => setVars(e.target.value)}
              placeholder="server=http://staging.example"
              className="w-full rounded-md border border-input bg-transparent px-2 py-1 font-mono text-xs shadow-xs outline-none focus-visible:ring-2 focus-visible:ring-ring/50"
            />
          )}
        </Field>
        <div className="-mt-2 text-muted-foreground">
          Kept in this browser with the other options: no passwords here. A secret goes under `secrets:` in the
          workspace, its value in the environment or a `.env` file.
        </div>
        <div className="grid grid-cols-2 gap-3">
          <Field label="Platform">
            {(id) => (
              <Select value={platform} onValueChange={setPlatform}>
                <SelectTrigger id={id} className="h-8">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={AS_WORKSPACE}>As the workspace says</SelectItem>
                  {PLATFORMS.map((p) => (
                    <SelectItem key={p} value={p}>
                      {p}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </Field>
          {(devices?.names ?? []).map((name) => (
            <Field key={name} label={`Device ${name}`}>
              {(id) => (
                <Select
                  value={picked[name] ?? AS_WORKSPACE}
                  onValueChange={(s) => setPicked((all) => ({ ...all, [name]: s }))}
                >
                  <SelectTrigger id={id} className="h-8">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value={AS_WORKSPACE}>As the plan says, else any</SelectItem>
                    {[...new Set([...attached, ...(picked[name] && picked[name] !== AS_WORKSPACE ? [picked[name]] : [])])].map(
                      (s) => (
                        <SelectItem key={s} value={s}>
                          {s}
                        </SelectItem>
                      ),
                    )}
                  </SelectContent>
                </Select>
              )}
            </Field>
          ))}
        </div>
        <DialogFooter>
          <Button type="button" variant="ghost" onClick={() => onSave({})}>
            Clear all
          </Button>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!!seedWrong || !!varsRead.wrong}>
            Save
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}

const FORMATS: Array<{ value: GuideFormat; label: string; detail: string }> = [
  {
    value: "md",
    label: "Markdown",
    detail: "index.md and its pictures, for a docs folder",
  },
  { value: "html", label: "Web page", detail: "index.html and its pictures" },
  {
    value: "pdf",
    label: "PDF",
    detail: "the web page, printed to index.pdf in Chrome or Edge",
  },
  {
    value: "video",
    label: "Video",
    detail: "an animated page, rendered to guide.mp4 in Chrome or Edge",
  },
];

/** What a guide can be written from: a plan, the flows picked, those in no plan. */
export interface GuideSource {
  key: string;
  label: string;
  plan?: string;
  flows?: string[];
}

/** `rehearse guide`: the flows run, and those that pass write their guide. */
export function MakeGuide({
  sources,
  note,
  onMake,
  onClose,
}: {
  sources: GuideSource[];
  /** Said above the choices, such as that the flow runs as saved. */
  note?: string;
  onMake: (source: GuideSource, guide: GuideChoice) => void;
  onClose: () => void;
}) {
  const [from, setFrom] = useState(sources[0]?.key ?? "");
  const [format, setFormat] = useState<GuideFormat>("html");
  const [allSteps, setAllSteps] = useState(false);
  const [crop, setCrop] = useState(false);
  const [locale, setLocale] = useState("");
  const source = sources.find((s) => s.key === from);
  return (
    <Dialog title="Make a guide" onClose={onClose}>
      <form
        className="space-y-3 text-xs"
        onSubmit={(e) => {
          e.preventDefault();
          if (!source) return;
          const g: GuideChoice = { format };
          if (allSteps) g.allSteps = true;
          if (crop) g.crop = true;
          if (locale.trim()) g.locale = locale.trim();
          onMake(source, g);
        }}
      >
        <div className="text-muted-foreground">
          The flows run, and each that passes writes its guide into the workspace's guides folder, from its steps with
          `say:`. As `rehearse guide`.
        </div>
        {note && <div className="text-amber-700 dark:text-amber-300">{note}</div>}
        {sources.length === 1 ? (
          <div>
            From <span className="font-mono">{sources[0].label}</span>
          </div>
        ) : (
          <Field label="From">
            {(id) => (
              <Select value={from} onValueChange={setFrom}>
                <SelectTrigger id={id} className="h-8">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {sources.map((s) => (
                    <SelectItem key={s.key} value={s.key}>
                      {s.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            )}
          </Field>
        )}
        <Field label="As">
          {(id) => (
            <Select value={format} onValueChange={(v) => setFormat(v as GuideFormat)}>
              <SelectTrigger id={id} className="h-8">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {FORMATS.map((f) => (
                  <SelectItem key={f.value} value={f.value}>
                    {f.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </Field>
        <div className="text-muted-foreground">{FORMATS.find((f) => f.value === format)?.detail}</div>
        <Label className="flex cursor-pointer items-start gap-2 font-normal">
          <Checkbox checked={allSteps} onCheckedChange={(c) => setAllSteps(c === true)} className="mt-0.5" />
          <span>
            Every step that touches an app
            <span className="block text-muted-foreground">
              In words made from the step, not only those with `say:`.
            </span>
          </span>
        </Label>
        {format !== "video" && (
          <Label className="flex cursor-pointer items-center gap-2 font-normal">
            <Checkbox checked={crop} onCheckedChange={(c) => setCrop(c === true)} />
            Each picture cut to the area around what the step touches
          </Label>
        )}
        <Field label="The apps' language">
          {(id) => (
            <Input
              id={id}
              value={locale}
              onChange={(e) => setLocale(e.target.value)}
              placeholder="As the device has it, e.g. de-DE"
            />
          )}
        </Field>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" disabled={!source}>
            Make it
          </Button>
        </DialogFooter>
      </form>
    </Dialog>
  );
}
