import { useEffect, useMemo, useState } from "react";
import { Check, Plus, RotateCcw, Save, Settings } from "lucide-react";
import { addSetting, hasKey } from "../flow/yaml";
import type { Studio } from "../useStudio";
import type { WorkspaceEdit } from "../useWorkspace";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card, CardHeader, CardTitle } from "./ui/card";
import { YamlEditor } from "./YamlEditor";

/** What each setting is for, and one to start from: those used most, first. */
const KNOWN: Record<string, { what: string; start: string }> = {
  apps: {
    what: "The apps flows name, as `app: shop`: a web address, or a build for each platform",
    start: "apps:\n  shop:\n    web: https://example.com\n    driver: outside",
  },
  platform: { what: "Where flows run, when more than one place could", start: "platform: web" },
  vars: { what: "Values every flow can use, as ${server}", start: "vars:\n  server: http://localhost:8080" },
  env: {
    what: "The environment variables flows may read, as ${env.NAME}. Passwords and keys go there, not in this file",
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
  includeTags: { what: "Run only flows with one of these tags", start: "includeTags: [smoke]" },
  excludeTags: { what: "Leave out flows with any of these tags", start: "excludeTags: [slow]" },
  continueOnFailure: { what: "Go on to the next flow when one fails", start: "continueOnFailure: true" },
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
}

export function SettingsView({ workspace, studio, dark, onRestart }: Props) {
  const { file, text, problems, dirty } = workspace;
  const [found, setFound] = useState<{ line: number } | null>(null);
  const { refresh } = workspace;
  useEffect(refresh, [refresh]);

  const placed = useMemo(() => problems.map((p) => ({ line: p.line ?? 1, message: p.message })), [problems]);
  const settings = useMemo(() => {
    const order = Object.keys(KNOWN);
    const rank = (n: string) => (order.includes(n) ? order.indexOf(n) : order.length);
    return [...(file?.settings ?? [])].sort((a, b) => rank(a.name) - rank(b.name));
  }, [file]);

  function pick(name: string) {
    const r = addSetting(text, name, KNOWN[name]?.start ?? `${name}: `);
    workspace.setText(r.text);
    setFound({ line: r.line });
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 p-3">
      {workspace.changed && studio.running && (
        <div className="flex shrink-0 items-center justify-between gap-3 rounded-lg border border-border bg-amber-500/10 px-3 py-2 text-xs text-amber-800 dark:text-amber-300">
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
            <CardTitle>
              <Settings className="h-3.5 w-3.5 text-muted-foreground" />
              {file?.path ?? "Settings"}
              {file?.yaml === null && <Badge variant="outline">New file</Badge>}
              {dirty && <Badge variant="warning">Not saved</Badge>}
            </CardTitle>
            <Button size="sm" disabled={!dirty || problems.length > 0} onClick={workspace.save}>
              <Save className="h-3 w-3" /> Save
            </Button>
          </CardHeader>
          {file && (
            <YamlEditor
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
                if (problems.length === 0) workspace.save();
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

        <Card className="flex flex-col overflow-hidden">
          <CardHeader className="shrink-0">
            <CardTitle>All settings</CardTitle>
          </CardHeader>
          <div className="min-h-0 flex-1 overflow-y-auto p-2">
            {settings.map((s) => {
              const there = hasKey(text, s.name);
              return (
                <button
                  key={s.name}
                  type="button"
                  onClick={() => pick(s.name)}
                  title={there ? "Go to it" : "Add it, with an example to change"}
                  className="flex w-full cursor-pointer items-start gap-2 rounded-md px-2 py-1.5 text-left hover:bg-accent"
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
                </button>
              );
            })}
          </div>
        </Card>
      </div>
    </div>
  );
}
