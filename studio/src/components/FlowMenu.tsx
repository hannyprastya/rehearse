import { useState } from "react";
import { BookOpen, Ellipsis, FlaskConical, SlidersHorizontal } from "lucide-react";
import { commandLine, summary } from "../lib/choices";
import type { Studio } from "../useStudio";
import { Button } from "./ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { MakeGuide, RunOptions, useRunChoices } from "./RunOptions";

/**
 * More to do with the open flow, after Save: run it as `rehearse test` runs it, with its report,
 * or make its guide. Both run the flow as saved, and are followed on the Runs page.
 */
export function FlowMenu({ studio, path, onStarted }: { studio: Studio; path: string; onStarted: () => void }) {
  const [kept, setChoices] = useRunChoices();
  // The flow is named, so tags don't pick it out: one that leaves it out would run nothing.
  const choices = { ...kept, includeTags: undefined, excludeTags: undefined };
  const [dialog, setDialog] = useState<"options" | "guide" | null>(null);
  const chosen = summary(choices);
  const unsaved = studio.dirty ? " It runs as saved: the changes here are not." : "";
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild disabled={studio.busy || studio.isShared}>
          <Button
            variant="outline"
            size="sm"
            aria-label="More with this flow"
            title={
              studio.isShared ? "Shared steps run in a flow that calls them" : "Run it as a test, or make its guide"
            }
          >
            <Ellipsis className="h-3 w-3" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem
            title={`From a fresh start, with a report in Runs: ${commandLine(choices, { flows: [path] })}.${unsaved}`}
            onSelect={() => {
              studio.runFlows([path], choices);
              onStarted();
            }}
          >
            <FlaskConical className="h-3 w-3" /> Run as a test{chosen ? ` (${chosen})` : ""}
          </DropdownMenuItem>
          <DropdownMenuItem onSelect={() => setDialog("guide")}>
            <BookOpen className="h-3 w-3" /> Make a guide…
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={() => setDialog("options")}>
            <SlidersHorizontal className="h-3 w-3" /> Run options…
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      {dialog === "options" && (
        <RunOptions
          choices={kept}
          devices={{ names: studio.info?.deviceNames ?? [], attached: () => studio.client.devices().then((d) => d.attached) }}
          onClose={() => setDialog(null)}
          onSave={(c) => {
            setChoices(c);
            setDialog(null);
          }}
        />
      )}
      {dialog === "guide" && (
        <MakeGuide
          sources={[{ key: "this", label: path, flows: [path] }]}
          note={unsaved.trim() || undefined}
          onClose={() => setDialog(null)}
          onMake={(_, guide) => {
            setDialog(null);
            studio.runFlows([path], { ...choices, guide });
            onStarted();
          }}
        />
      )}
    </>
  );
}
