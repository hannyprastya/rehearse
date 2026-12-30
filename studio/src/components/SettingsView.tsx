import { useEffect, useMemo, useState } from "react";
import { Check, Plus, RotateCcw, Save } from "lucide-react";
import { addSetting, hasKey } from "../flow/yaml";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import type { WorkspaceEdit } from "../useWorkspace";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { DevicesCard } from "./DevicesCard";
import { YamlEditor } from "./YamlEditor";

/** What each setting is for, and one to start from: those used most, first. */
const KNOWN: Record<string, { what: string; start: string }> = {
  apps: {
    what: "The apps flows name, as `app: shop`: a web address, or a build for each platform",
    start: "apps:\n  shop:\n    web: https://example.com\n    driver: outside",
  },
  platform: { what: "Where flows run, when more than one place could", start: "platform: web" },
  vars: { what: "Values every flow can use, as ${server}", start: "vars:\n  server: http://localhost:8080" },
  environments: {
    what: "Where flows run, such as dev and stg, and what differs there. One can have a file of its own instead",
    start: "environments:\n  dev:\n    vars:\n      site: https://example.com",
  },
  environment: { what: "The environment used when you don't choose one", start: "environment: dev" },
  agents: { what: "Whether an AI agent may take steps here. With false it can only look", start: "agents: false" },
  env: {
    what: "The environment variables flows may read, as ${env.NAME}. Set passwords and keys in the terminal or in .env, not in this file",
    start: "env: [MY_PASSWORD]",
  },
  secrets: {
    what: "What is shown as *** in logs and results. An environment variable is written env.NAME",
    start: "secrets: [env.MY_PASSWORD]",
  },
  ai: {
    what: "The model `ai:` steps and the AI tab ask. keyEnv names the variable its key is in",
    start: "ai:\n  provider: anthropic\n  model: claude-opus-5-5\n  keyEnv: ANTHROPIC_API_KEY",
  },
  flows: { what: "Which files are flows", start: 'flows: ["flows/**/*.yaml"]' },
  plans: {
    what: "Named sets of flows, each with its environment, devices and values: a Run button each, and rehearse test --plan",
    start: "plans:\n  smoke:\n    flows: [flows/login]\n    tags:\n      include: [smoke]",
  },
  timeouts: {
    what: "How long a step, a launch and the rest may take",
    start: "timeouts:\n  step: 10s\n  launch: 30s",
  },
  setup: {
    what: "Programs started before every flow, such as your server",
    start: "setup:\n  - start: [my-server]\n    ready: { http: http://localhost:8080/health }",
  },
  accounts: {
    what: "Who `http` steps sign in as",
    start:
      'accounts:\n  manager: { post: "${server}/login", body: { user: manager, password: "${env.MY_PASSWORD}" }, token: $.token }',
  },
  screenshots: { what: "When pictures are kept: all, failures or none", start: "screenshots: all" },
  name: { what: "The suite's name in reports", start: "name: my-app" },
  order: { what: "Flows that run first, by file name", start: "order: [sign-in]" },
  tags: { what: "Which flows run, by their tags", start: "tags:\n  include: [smoke]\n  exclude: [slow]" },
  continueOnFailure: { what: "Go on to the next flow when one fails", start: "continueOnFailure: true" },
  retries: { what: "Run a flow that failed again, from a fresh start: passing then, it is marked flaky", start: "retries: 1" },
  failOnAppError: { what: "An error the app throws fails the step it came in", start: "failOnAppError: true" },
  output: { what: "Where results go", start: "output: rehearse-results" },
  reverse: { what: "Ports of this machine that Android apps reach", start: "reverse: [8080]" },
  guide: { what: "How guides and their videos look", start: "guide:\n  theme: light" },
};

interface Props {
  workspace: WorkspaceEdit;
  studio: Studio;
  dark: boolean;
  /** Starts the app afresh, where its screen can be seen. */
  onRestart: () => void;
  onNewEnvironment: () => void;
}

export function SettingsView({ workspace, studio, dark, onRestart, onNewEnvironment }: Props) {
  const { files, file, text, problems, dirtyFiles } = workspace;
  const [found, setFound] = useState<{ line: number } | null>(null);
  const { refresh } = workspace;
  useEffect(refresh, [refresh]);

  const placed = useMemo(() => problems.map((p) => ({ line: p.line ?? 1, message: p.message })), [problems]);
  const settings = useMemo(() => {
    const order = Object.keys(KNOWN);
    const rank = (n: string) => (order.includes(n) ? order.indexOf(n) : order.length);
    return [...workspace.settings].sort((a, b) => rank(a.name) - rank(b.name));
  }, [workspace.settings]);

  function pick(name: string) {
    const r = addSetting(text, name, KNOWN[name]?.start ?? `${name}: `);
    workspace.setText(r.text);
    setFound({ line: r.line });
  }

  return (
    <div className="enter flex min-h-0 flex-1 flex-col gap-2 p-3">
      {workspace.changed && studio.running && (
        <div className="enter-strip flex shrink-0 items-center justify-between gap-3 rounded-lg border border-border bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
          Saved. The running app still goes by the settings it was started with.
          <Button
            size="xs"
            variant="outline"
            disabled={studio.busy}
            onClick={() => {
              workspace.settled();
              onRestart();
            }}
          >
            <RotateCcw className="h-3 w-3" /> Restart the app
          </Button>
        </div>
      )}
      <div className="grid min-h-0 flex-1 grid-cols-[1fr_minmax(18rem,36%)] gap-3">
        <Card className="flex flex-col overflow-hidden">
          <CardHeader className="shrink-0">
            <div className="flex min-w-0 items-center gap-1 overflow-x-auto">
              {files.map((f) => (
                <Button
                  key={f}
                  variant="ghost"
                  size="sm"
                  onClick={() => workspace.open(f)}
                  className={cn(
                    "shrink-0 px-2 font-mono text-sm",
                    f === file ? "bg-accent font-medium" : "font-normal text-muted-foreground hover:text-foreground",
                  )}
                >
                  {f}
                  {dirtyFiles.includes(f) && <span title="Not saved" className="h-1.5 w-1.5 rounded-full bg-amber-500" />}
                </Button>
              ))}
              <Button variant="ghost" size="sm" onClick={onNewEnvironment}>
                <Plus className="h-3.5 w-3.5" /> Environment
              </Button>
              {workspace.fresh && <Badge variant="outline">New file</Badge>}
            </div>
            <Button size="sm" disabled={!workspace.canSave} onClick={workspace.save}>
              <Save className="h-3 w-3" /> Save
            </Button>
          </CardHeader>
          {file && (
            <YamlEditor
              key={file}
              text={text}
              dark={dark}
              problems={placed}
              goTo={found}
              complete={(ctx) => {
                const word = ctx.matchBefore(/^[a-zA-Z]*/);
                if (!word || (word.from === word.to && !ctx.explicit)) return null;
                return {
                  from: word.from,
                  options: settings.map((s) => ({
                    label: s.name,
                    apply: KNOWN[s.name]?.start ?? `${s.name}: `,
                    info: KNOWN[s.name]?.what ?? s.detail ?? undefined,
                    type: "property",
                  })),
                };
              }}
              onChange={workspace.setText}
              onSave={() => {
                if (workspace.canSave) workspace.save();
              }}
            />
          )}
          {problems.length > 0 && (
            <div className="max-h-28 shrink-0 overflow-y-auto border-t border-border bg-rose-500/10 px-3 py-2 text-xs text-rose-700 dark:text-rose-300">
              {problems.map((p, i) => (
                <div key={i}>
                  {p.line !== null && `Line ${p.line}: `}
                  {p.message}
                </div>
              ))}
            </div>
          )}
        </Card>

        <div className="flex min-h-0 flex-col gap-3">
          <DevicesCard studio={studio} />
          <Card className="flex min-h-0 flex-1 flex-col overflow-hidden">
            <CardHeader className="shrink-0">
              <CardTitle>Settings for this file</CardTitle>
            </CardHeader>
            <div className="min-h-0 flex-1 overflow-y-auto p-2">
              {settings.map((s) => {
                const there = hasKey(text, s.name);
                return (
                  <Button
                    key={s.name}
                    variant="ghost"
                    onClick={() => pick(s.name)}
                    title={there ? "Go to it" : "Add it, with an example to change"}
                    className="h-auto w-full items-start justify-start gap-2 px-2 py-1.5 text-left font-normal whitespace-normal"
                  >
                    {there ? (
                      <Check className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-500" />
                    ) : (
                      <Plus className="mt-0.5 h-3.5 w-3.5 shrink-0 text-muted-foreground" />
                    )}
                    <span className="min-w-0">
                      <span className="block font-mono text-sm">{s.name}</span>
                      <span className="block text-xs text-muted-foreground">{KNOWN[s.name]?.what ?? s.detail}</span>
                    </span>
                  </Button>
                );
              })}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
