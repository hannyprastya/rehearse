import { useState } from "react";
import { Play, Square } from "lucide-react";
import { cn } from "../lib/utils";
import type { Studio } from "../useStudio";
import { Button } from "./ui/button";
import { Card } from "./ui/card";

/** Several flows run one after another, as `rehearse test` runs them. */
export function RunFlows({ studio, flows }: { studio: Studio; flows: string[] }) {
  const { batch } = studio;
  const [choosing, setChoosing] = useState(false);
  const [left, setLeft] = useState<string[]>([]);
  const picked = flows.filter((f) => !left.includes(f));
  const on = studio.environments.chosen;

  return (
    <Card className="shrink-0 p-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        {batch?.running ? (
          <Button size="sm" variant="destructive" onClick={studio.stopFlows} title="Stop after the step that is running">
            <Square className="h-3 w-3" /> Stop
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={studio.busy || picked.length === 0}
            onClick={() => {
              setChoosing(false);
              studio.runFlows(picked);
            }}
            title="Runs them as saved, each from a fresh start. The app running now ends first"
          >
            <Play className="h-3 w-3" /> Run {picked.length === flows.length ? "all flows" : `${picked.length} of ${flows.length}`}
          </Button>
        )}
        {!batch?.running && flows.length > 1 && (
          <Button size="sm" variant="outline" onClick={() => setChoosing((c) => !c)}>
            Choose
          </Button>
        )}
        <span className="text-xs text-muted-foreground">
          {on ? `In ${on}. ` : ""}
          {studio.dirty && "The open flow has changes not saved: it runs as it was saved. "}
          {batch?.running && `${batch.flows.filter((f) => f.status).length} done.`}
        </span>
      </div>
      {choosing && (
        <div className="mt-2 grid max-h-48 grid-cols-2 gap-x-4 overflow-y-auto">
          {flows.map((f) => (
            <label key={f} className="flex min-w-0 cursor-pointer items-center gap-2 py-0.5 font-mono text-xs">
              <input
                type="checkbox"
                checked={!left.includes(f)}
                onChange={(e) => setLeft((all) => (e.target.checked ? all.filter((x) => x !== f) : [...all, f]))}
              />
              <span className="truncate">{f}</span>
            </label>
          ))}
        </div>
      )}
      {batch && (batch.flows.length > 0 || batch.said) && (
        <div className="mt-2 max-h-48 space-y-0.5 overflow-y-auto text-xs">
          {batch.flows.map((f) => (
            <div key={f.file} className="flex items-start gap-2">
              <span
                className={cn(
                  "mt-1.5 h-2 w-2 shrink-0 rounded-full",
                  !f.status ? "animate-pulse bg-indigo-500" : f.status === "passed" ? "bg-emerald-500" : "bg-rose-500",
                )}
              />
              <span className="font-mono">{f.file}</span>
              <span className="min-w-0 break-words text-muted-foreground">
                {f.status ?? "running"}
                {f.ms !== undefined && ` in ${(f.ms / 1000).toFixed(1)} s`}
                {f.message && `: ${f.message}`}
              </span>
            </div>
          ))}
          {batch.said && <div className="whitespace-pre-wrap pt-1 font-medium">{batch.said}</div>}
        </div>
      )}
    </Card>
  );
}
