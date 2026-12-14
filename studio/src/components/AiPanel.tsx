import { useState } from "react";
import { Bot, Play, Plus, Send, Sparkles, Square } from "lucide-react";
import type { AiMessage, StudioInfo } from "../api/types";
import { cn } from "../lib/utils";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Input } from "./ui/input";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

interface Props {
  aiInfo: StudioInfo["ai"];
  messages: AiMessage[];
  busy: boolean;
  agentRunning: boolean;
  onSendChat: (prompt: string) => void;
  onStartAgent: (goal: string) => void;
  onStopAgent: () => void;
  onExecuteProposed: (yaml: string, mode: "run" | "insert") => void;
}

const QUICK_CHIPS = [
  "Add offline sale steps",
  "Assert visible screen state",
  "Read order total into variable",
];

export function AiPanel({
  aiInfo,
  messages,
  busy,
  agentRunning,
  onSendChat,
  onStartAgent,
  onStopAgent,
  onExecuteProposed,
}: Props) {
  const [mode, setMode] = useState<"chat" | "agent">("chat");
  const [input, setInput] = useState("");

  function submit() {
    const text = input.trim();
    if (!text) return;
    setInput("");
    if (mode === "agent") {
      onStartAgent(text);
    } else {
      onSendChat(text);
    }
  }

  return (
    <div className="flex flex-1 min-h-0 flex-col">
      <div className="flex items-center justify-between gap-2 border-b border-border px-3 py-2">
        <div className="flex min-w-0 items-center gap-1.5">
          <Badge variant="info" className="truncate">
            <Sparkles className="h-3 w-3 shrink-0" />
            <span className="truncate">
              {aiInfo.configured ? `${aiInfo.provider} · ${aiInfo.model}` : "AI not configured"}
            </span>
          </Badge>
          {aiInfo.local && <Badge variant="success">Local</Badge>}
        </div>
        <Tabs value={mode} onValueChange={(v) => setMode(v as "chat" | "agent")}>
          <TabsList className="h-7">
            <TabsTrigger value="chat" className="h-6 px-2 text-[11px]">
              Chat
            </TabsTrigger>
            <TabsTrigger value="agent" className="h-6 px-2 text-[11px]">
              <Bot className="h-3 w-3" /> Agent
            </TabsTrigger>
          </TabsList>
        </Tabs>
      </div>

      {mode === "agent" && (
        <div className="border-b border-border bg-muted/50 px-3 py-1.5 text-[11px] text-muted-foreground">
          Agent mode runs steps live and appends passing steps. Shell{" "}
          <code className="rounded bg-muted px-1 font-mono">run</code> steps stay blocked unless{" "}
          <code className="rounded bg-muted px-1 font-mono">--allow-commands</code> is set.
        </div>
      )}

      <div className="flex-1 min-h-0 space-y-2.5 overflow-y-auto p-3">
        {messages.length === 0 && (
          <div className="rounded-lg border border-dashed border-border bg-muted/30 p-3 text-xs text-muted-foreground">
            {mode === "chat"
              ? "Ask your local AI assistant to write steps, fix a failing selector, or assert what's on the current screen. No login required."
              : 'Describe a user journey goal (e.g. "Sign in with 1234 and complete an offline sale") and the agent will drive the app step-by-step.'}
          </div>
        )}

        {messages.map((m) => (
          <div
            key={m.id}
            className={cn(
              "rounded-lg border border-border p-2.5 text-xs",
              m.role === "user" && "ml-6 bg-primary text-primary-foreground border-transparent",
              m.role === "assistant" && "bg-card shadow-xs",
              m.role === "agent" && "bg-muted/40 border-l-2 border-l-indigo-500"
            )}
          >
            <div
              className={cn(
                "mb-1 flex items-center justify-between text-[10.5px]",
                m.role === "user" ? "text-primary-foreground/75" : "text-muted-foreground"
              )}
            >
              <span className="font-medium">
                {m.role === "user"
                  ? "You"
                  : m.role === "agent"
                    ? `Agent · Turn ${m.agentStep?.turn ?? ""}`
                    : "Rehearse AI"}
              </span>
              <span>{m.time}</span>
            </div>
            <div className="leading-relaxed">{m.text}</div>

            {m.agentStep && (
              <div className="mt-2 flex items-center justify-between gap-2 rounded-md border border-border bg-card px-2 py-1.5">
                <code className="truncate font-mono text-[11px]">{m.agentStep.yaml}</code>
                <Badge variant={m.agentStep.status === "passed" ? "success" : "destructive"} className="shrink-0">
                  {m.agentStep.status} {m.agentStep.durationMs ? `· ${m.agentStep.durationMs}ms` : ""}
                </Badge>
              </div>
            )}

            {m.proposedSteps &&
              m.proposedSteps.map((ps, idx) => (
                <div key={idx} className="mt-2 rounded-md border border-border bg-muted/40 p-2">
                  <div className="font-mono text-[11px] font-medium text-foreground break-all">{ps.yaml}</div>
                  <div className="mt-0.5 text-[11px] text-muted-foreground">{ps.reason}</div>
                  <div className="mt-2 flex gap-1.5">
                    <Button size="xs" disabled={busy} onClick={() => onExecuteProposed(ps.yaml, "run")}>
                      <Play className="h-2.5 w-2.5" /> Run & Insert
                    </Button>
                    <Button variant="outline" size="xs" onClick={() => onExecuteProposed(ps.yaml, "insert")}>
                      <Plus className="h-2.5 w-2.5" /> Insert
                    </Button>
                  </div>
                </div>
              ))}
          </div>
        ))}
      </div>

      {!agentRunning && (
        <div className="flex flex-wrap gap-1.5 px-3 pt-1.5">
          {QUICK_CHIPS.map((chip) => (
            <Button
              key={chip}
              variant="outline"
              size="xs"
              className="text-[11px] font-normal text-muted-foreground hover:text-foreground"
              onClick={() => (mode === "agent" ? onStartAgent(chip) : onSendChat(chip))}
            >
              {chip}
            </Button>
          ))}
        </div>
      )}

      <div className="flex items-center gap-2 border-t border-border p-2.5 mt-2">
        <Input
          value={input}
          disabled={busy || agentRunning}
          onChange={(e) => setInput(e.target.value)}
          placeholder={
            mode === "agent"
              ? "Goal for agent (e.g. Sign in and sell Coffee beans)…"
              : "Ask AI about this screen or flow…"
          }
          onKeyDown={(e) => {
            if (e.key === "Enter") submit();
          }}
        />
        {agentRunning ? (
          <Button variant="destructive" onClick={onStopAgent}>
            <Square className="h-3 w-3" /> Stop
          </Button>
        ) : (
          <Button disabled={busy || !input.trim()} onClick={submit}>
            <Send className="h-3 w-3" /> {mode === "agent" ? "Run" : "Send"}
          </Button>
        )}
      </div>
    </div>
  );
}
