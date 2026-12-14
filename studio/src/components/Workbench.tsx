import { Braces, ListTree, PanelRightClose, Sparkles, Terminal } from "lucide-react";
import type { AiMessage, LogEntry, ScreenView, StudioInfo } from "../api/types";
import { cn } from "../lib/utils";
import { AiPanel } from "./AiPanel";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

interface Props {
  aiInfo: StudioInfo["ai"];
  screen: ScreenView | null;
  hoveredRef: string | null;
  selectedRef: string | null;
  logs: LogEntry[];
  vars: Record<string, unknown>;
  aiMessages: AiMessage[];
  aiBusy: boolean;
  agentRunning: boolean;
  onHoverRef: (ref: string | null) => void;
  onSelectRef: (ref: string | null) => void;
  onSendChat: (prompt: string) => void;
  onStartAgent: (goal: string) => void;
  onStopAgent: () => void;
  onExecuteProposed: (yaml: string, mode: "run" | "insert") => void;
  onCollapse?: () => void;
}

export function Workbench({
  aiInfo,
  screen,
  hoveredRef,
  selectedRef,
  logs,
  vars,
  aiMessages,
  aiBusy,
  agentRunning,
  onHoverRef,
  onSelectRef,
  onSendChat,
  onStartAgent,
  onStopAgent,
  onExecuteProposed,
  onCollapse,
}: Props) {
  return (
    <Card className="flex h-full flex-col overflow-hidden">
      <Tabs defaultValue="ai" className="flex h-full flex-col">
        <div className="flex shrink-0 items-center justify-between gap-1.5 border-b border-border px-2.5 py-2">
          <TabsList className="flex-1 justify-start">
            <TabsTrigger value="ai" className="flex-1">
              <Sparkles className="h-3 w-3" /> AI
            </TabsTrigger>
            <TabsTrigger value="tree" className="flex-1">
              <ListTree className="h-3 w-3" /> Tree
              {screen && (
                <Badge variant="outline" className="ml-0.5 px-1.5 py-0 text-[10px]">
                  {screen.elements.length}
                </Badge>
              )}
            </TabsTrigger>
            <TabsTrigger value="logs" className="flex-1">
              <Terminal className="h-3 w-3" /> Logs
              <Badge variant="outline" className="ml-0.5 px-1.5 py-0 text-[10px]">
                {logs.length}
              </Badge>
            </TabsTrigger>
            <TabsTrigger value="vars" className="flex-1">
              <Braces className="h-3 w-3" /> Vars
            </TabsTrigger>
          </TabsList>
          {onCollapse && (
            <Button variant="ghost" size="icon" onClick={onCollapse} title="Collapse Workbench">
              <PanelRightClose className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>

        <TabsContent value="ai">
          <AiPanel
            aiInfo={aiInfo}
            messages={aiMessages}
            busy={aiBusy}
            agentRunning={agentRunning}
            onSendChat={onSendChat}
            onStartAgent={onStartAgent}
            onStopAgent={onStopAgent}
            onExecuteProposed={onExecuteProposed}
          />
        </TabsContent>

        <TabsContent value="tree">
          <div className="flex-1 min-h-0 overflow-y-auto p-2">
            {screen?.elements.map((el) => (
              <div
                key={el.ref}
                className={cn(
                  "flex cursor-pointer items-center gap-1.5 rounded-md px-2 py-1 font-mono text-[11.5px] transition-colors",
                  hoveredRef === el.ref && "bg-accent",
                  selectedRef === el.ref && "bg-primary text-primary-foreground"
                )}
                style={{ paddingLeft: 8 + el.depth * 14 }}
                onMouseEnter={() => onHoverRef(el.ref)}
                onMouseLeave={() => onHoverRef(null)}
                onClick={() => onSelectRef(el.ref)}
              >
                <span className="opacity-60">{el.ref}</span>
                <span className="font-semibold">{el.role}</span>
                {el.label && <span className="truncate opacity-85">"{el.label}"</span>}
                {el.id && (
                  <span className="rounded bg-muted px-1 text-[10px] text-muted-foreground">
                    id={el.id}
                  </span>
                )}
                {el.t && (
                  <span className="rounded bg-muted px-1 text-[10px] text-muted-foreground">
                    t={el.t}
                  </span>
                )}
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="logs">
          <div className="flex-1 min-h-0 divide-y divide-border overflow-y-auto font-mono text-[11.5px]">
            {logs.map((l) => (
              <div
                key={l.id}
                className={cn(
                  "grid grid-cols-[62px_1fr] gap-2 px-3 py-1.5",
                  l.level === "error" && "bg-rose-500/10 text-rose-700 dark:text-rose-400",
                  l.level === "warning" && "bg-amber-500/10 text-amber-700 dark:text-amber-400"
                )}
              >
                <span className="text-muted-foreground">{l.time}</span>
                <span className="break-words">
                  {l.app && <span className="mr-1.5 font-semibold text-indigo-600 dark:text-indigo-400">[{l.app}]</span>}
                  {l.message}
                </span>
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="vars">
          <div className="flex-1 min-h-0 overflow-y-auto">
            <table className="w-full border-collapse font-mono text-xs">
              <thead>
                <tr className="border-b border-border bg-muted/40 text-left text-[10.5px] uppercase text-muted-foreground">
                  <th className="px-3 py-2 font-semibold">Variable</th>
                  <th className="px-3 py-2 font-semibold">Value</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {Object.entries(vars).map(([k, v]) => (
                  <tr key={k} className="hover:bg-muted/30">
                    <td className="px-3 py-2 font-medium text-foreground">{k}</td>
                    <td className="px-3 py-2 text-muted-foreground">
                      {v === "***" ? (
                        <Badge variant="warning" className="font-mono">
                          ***
                        </Badge>
                      ) : typeof v === "string" ? (
                        v
                      ) : (
                        JSON.stringify(v)
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </TabsContent>
      </Tabs>
    </Card>
  );
}
