import { useEffect, useRef, useState } from "react";
import { Bot, Play, Plus, Send, Square } from "lucide-react";
import { writeStep } from "../flow/yaml";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Spinner, useElapsed } from "./ui/activity";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

const QUESTIONS = ["What should I check on this screen?", "Suggest the next steps", "Is any step of this flow fragile?"];

export function AiPanel({ studio }: { studio: Studio }) {
  const [mode, setMode] = useState<"chat" | "agent">("chat");
  const [input, setInput] = useState("");
  // The suggestions already in the flow, by message and place: each is added once.
  const [added, setAdded] = useState<Record<string, "ran" | "added">>({});
  const mark = (key: string, how: "ran" | "added") => setAdded((a) => ({ ...a, [key]: how }));
  const end = useRef<HTMLDivElement | null>(null);
  const { messages, thinking, agentBusy } = studio;
  const ai = studio.info?.ai;
  const elapsed = useElapsed(thinking || agentBusy, agentBusy ? "agent" : "chat");

  useEffect(() => {
    end.current?.scrollIntoView({ block: "nearest" });
  }, [messages.length, thinking]);

  if (ai?.problem) {
    return (
      <div className="space-y-2 p-4 text-xs text-muted-foreground">
        <div className="font-medium text-foreground">No model to ask yet</div>
        <div className="break-words">{ai.problem}</div>
        <div>
          Put the key in a <code className="font-mono">.env</code> file beside rehearse.yaml, kept out of git: Studio
          finds it within seconds. Or set it in the terminal, and start `rehearse studio` from there. The workspace's{" "}
          <code className="font-mono">ai:</code> in rehearse.yaml can name another provider, or a model on this machine.
        </div>
      </div>
    );
  }

  const barred = mode === "agent" && !studio.agents;
  const able = studio.running && !thinking && !studio.busy && !barred;

  function submit(text: string) {
    if (!text.trim() || !able) return;
    setInput("");
    if (mode === "agent") studio.setGoal(text.trim());
    else studio.ask(text.trim());
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border px-3 py-2">
        <Tabs value={mode} onValueChange={(v) => setMode(v as "chat" | "agent")}>
          <TabsList className="h-7">
            <TabsTrigger value="chat" className="h-6 px-2 text-xs">
              Ask
            </TabsTrigger>
            <TabsTrigger value="agent" className="h-6 px-2 text-xs">
              <Bot className="h-3 w-3" /> Agent
            </TabsTrigger>
          </TabsList>
        </Tabs>
        <span className="truncate text-xs text-muted-foreground">{ai?.model}</span>
      </div>

      <div className="shrink-0 border-b border-border bg-muted/50 px-3 py-1.5 text-xs text-muted-foreground">
        Each message sends this screen and the flow to {ai?.provider}, with secrets covered.
        {mode === "agent" && " The agent runs steps on the app by itself, and adds those that pass to the flow."}
        {barred && (
          <div className="mt-1 font-medium text-amber-700 dark:text-amber-300">
            The agent is off in this environment: it has `agents: false`.
          </div>
        )}
      </div>

      <div className="min-h-0 flex-1 space-y-2.5 overflow-y-auto p-3 text-xs">
        {messages.length === 0 && (
          <div className="text-muted-foreground">
            {mode === "chat"
              ? "Ask for steps, or about what is on the screen. Nothing runs until you click it."
              : "Give the agent a goal, such as “Sign in and open the settings”."}
          </div>
        )}
        {messages.map((m) => (
          <div
            key={m.id}
            className={cn(
              "enter rounded-lg border border-border p-2.5",
              m.from === "person" && "ml-6 border-transparent bg-primary text-primary-foreground",
              m.from === "model" && "bg-card",
              m.from === "agent" && "bg-muted/40",
            )}
          >
            <div className="whitespace-pre-wrap break-words leading-relaxed">{m.text}</div>
            {m.turn && (
              <div className="mt-1.5 space-y-1">
                <div className="flex items-start justify-between gap-2">
                  <code className="whitespace-pre-wrap break-all font-mono text-xs">{m.turn.step}</code>
                  <Badge variant={m.turn.status === "failed" ? "destructive" : "success"} className="shrink-0">
                    {m.turn.status}
                  </Badge>
                </div>
                {m.turn.failure && <div className="text-rose-600 dark:text-rose-400">{m.turn.failure.message}</div>}
              </div>
            )}
            {m.proposals?.map((p, i) => (
              <div key={i} className="mt-2 rounded-md border border-border bg-muted/40 p-2">
                <code className="whitespace-pre-wrap break-all font-mono text-xs">
                  {p.written ? writeStep(p.written) : p.text}
                </code>
                <div className="mt-0.5 text-muted-foreground">{p.why}</div>
                {p.problem && <div className="mt-0.5 text-rose-600 dark:text-rose-400">{p.problem}</div>}
                {p.written && added[`${m.id}:${i}`] && (
                  <div className="mt-2 text-xs font-medium text-emerald-700 dark:text-emerald-400">
                    {added[`${m.id}:${i}`] === "ran" ? "Ran, passed and added to the flow" : "Added to the flow"}
                  </div>
                )}
                {p.written && !added[`${m.id}:${i}`] && (
                  <div className="mt-2 flex items-center gap-1.5">
                    {p.runs && (
                      <Button
                        size="xs"
                        disabled={!able}
                        onClick={() => {
                          const step = p.written;
                          if (step)
                            void studio.runAndAdd(step).then((ok) => ok && mark(`${m.id}:${i}`, "ran"));
                        }}
                      >
                        <Play className="h-2.5 w-2.5" /> Run and add
                      </Button>
                    )}
                    <Button
                      variant="outline"
                      size="xs"
                      onClick={() => p.written && studio.add(p.written) && mark(`${m.id}:${i}`, "added")}
                    >
                      <Plus className="h-2.5 w-2.5" /> Only add
                    </Button>
                    {!p.runs && (
                      <span className="text-xs text-muted-foreground">Does more than use the screen: read it first.</span>
                    )}
                  </div>
                )}
              </div>
            ))}
          </div>
        ))}
        {(thinking || agentBusy) && (
          <div className="flex items-center gap-2 rounded-lg border border-indigo-500/25 bg-indigo-500/10 px-2.5 py-2 text-indigo-700 dark:text-indigo-300">
            <Spinner className="h-3.5 w-3.5 text-indigo-500" />
            <span className="font-medium">{agentBusy ? "Agent is working…" : "Thinking…"}</span>
            <span className="ml-auto font-mono text-[0.6875rem] tabular-nums opacity-75">{elapsed}</span>
          </div>
        )}
        <div ref={end} />
      </div>

      {mode === "chat" && messages.length === 0 && (
        <div className="flex shrink-0 flex-wrap gap-1.5 px-3 pb-2">
          {QUESTIONS.map((q) => (
            <Button key={q} variant="outline" size="xs" className="font-normal" disabled={!able} onClick={() => submit(q)}>
              {q}
            </Button>
          ))}
        </div>
      )}

      <form
        className="flex shrink-0 items-center gap-2 border-t border-border p-2.5"
        onSubmit={(e) => {
          e.preventDefault();
          submit(input);
        }}
      >
        <Input
          value={input}
          disabled={!studio.running || agentBusy || barred}
          onChange={(e) => setInput(e.target.value)}
          placeholder={!studio.running ? "Start the app first" : mode === "agent" ? "A goal for the agent" : "Ask about this screen"}
        />
        {agentBusy ? (
          <Button type="button" variant="destructive" disabled={studio.stoppingAgent} onClick={studio.stopAgent}>
            {studio.stoppingAgent ? (
              <>
                <Spinner className="h-3 w-3" /> Stopping…
              </>
            ) : (
              <>
                <Square className="h-3 w-3" /> Stop
              </>
            )}
          </Button>
        ) : (
          <Button type="submit" disabled={!able || !input.trim()}>
            <Send className="h-3 w-3" /> {mode === "agent" ? "Start" : "Ask"}
          </Button>
        )}
      </form>
    </div>
  );
}
