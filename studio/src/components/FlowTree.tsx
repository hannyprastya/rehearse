/** The sidebar's flows as a tree: by folder, or by the workspace's plans, as the person chooses. */
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { ChevronRight, Folder as FolderIcon, ListChecks } from "lucide-react";
import type { Plan } from "../api/types";
import { cn } from "../lib/utils";
import { folderTree, planGroups, pruned, shortPath, commonFolder, type Folder } from "../lib/tree";
import { Button } from "./ui/button";
import { Tabs, TabsList, TabsTrigger } from "./ui/tabs";

export type TreeBy = "folders" | "plans";

/** Where the choice is kept, so the page opens as it was left. */
const KEPT = "rehearse.studio.flowsBy";

/** By plans when the workspace has any, else by folders, unless the person chose. */
export function useTreeBy(hasPlans: boolean): [TreeBy, (by: TreeBy) => void] {
  const [chosen, setChosen] = useState<TreeBy | null>(() => {
    const kept = localStorage.getItem(KEPT);
    return kept === "folders" || kept === "plans" ? kept : null;
  });
  const by: TreeBy = hasPlans ? (chosen ?? "plans") : "folders";
  const choose = (b: TreeBy) => {
    localStorage.setItem(KEPT, b);
    setChosen(b);
  };
  return [by, choose];
}

interface Props {
  paths: string[];
  plans: Plan[];
  /** What is typed in the find box: only flows whose path holds it, with every folder open. */
  find: string;
  /** A flow's line, given the words to show for it. */
  entry: (path: string, label: string, depth: number) => ReactNode;
  /** What Check all found wrong with a plan, when anything. */
  planProblem?: (name: string) => string | undefined;
}

/** The flows, by folder or by plan. */
export function FlowTree({ paths, plans, find, entry, planProblem }: Props) {
  const [by, setBy] = useTreeBy(plans.length > 0);
  const [closed, setClosed] = useState<Set<string>>(new Set());
  const looking = find.trim().toLowerCase();
  const keep = (p: string) => p.toLowerCase().includes(looking);
  const root = useMemo(() => commonFolder(paths), [paths]);
  const toggle = (key: string) =>
    setClosed((all) => {
      const next = new Set(all);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  const open = (key: string) => looking !== "" || !closed.has(key);
  // Opened afresh when the list changes a lot, such as another workspace's.
  useEffect(() => setClosed(new Set()), [root]);

  return (
    <div className="space-y-0.5">
      {plans.length > 0 && (
        <Tabs value={by} onValueChange={(v) => setBy(v as TreeBy)} className="px-1 pb-1">
          <TabsList className="h-7 w-full">
            <TabsTrigger value="plans" className="flex-1 py-0.5">
              <ListChecks className="h-3 w-3" /> Plans
            </TabsTrigger>
            <TabsTrigger value="folders" className="flex-1 py-0.5">
              <FolderIcon className="h-3 w-3" /> Folders
            </TabsTrigger>
          </TabsList>
        </Tabs>
      )}
      {by === "plans" ? (
        planGroups(paths, plans).map((g) => {
          const files = g.files.filter(keep);
          if (looking !== "" && files.length === 0) return null;
          return (
            <div key={g.key}>
              <Heading
                open={open(g.key)}
                onToggle={() => toggle(g.key)}
                count={files.length}
                depth={0}
                muted={g.rest}
                problem={g.rest ? undefined : planProblem?.(g.name)}
                title={g.rest ? "Flows no plan runs" : `Plan ${g.name}: the flows its Run button runs`}
              >
                {g.name}
              </Heading>
              {open(g.key) && files.map((f) => entry(f, shortPath(f, root), 1))}
            </div>
          );
        })
      ) : (
        <FolderLines folder={pruned(folderTree(paths, root), keep)} top open={open} toggle={toggle} entry={entry} depth={0} />
      )}
    </div>
  );
}

function FolderLines({
  folder,
  top,
  open,
  toggle,
  entry,
  depth,
}: {
  folder: Folder | null;
  top?: boolean;
  open: (key: string) => boolean;
  toggle: (key: string) => void;
  entry: Props["entry"];
  depth: number;
}) {
  if (!folder) return null;
  // The folders every flow shares are no level of their own.
  const inner = top ? depth : depth + 1;
  const lines = (
    <>
      {folder.folders.map((f) => (
        <FolderLines key={f.key} folder={f} open={open} toggle={toggle} entry={entry} depth={inner} />
      ))}
      {folder.files.map((f) => entry(f, f.split("/").pop() ?? f, inner))}
    </>
  );
  if (top) return lines;
  return (
    <div>
      <Heading open={open(folder.key)} onToggle={() => toggle(folder.key)} depth={depth} title={folder.key}>
        {folder.name}
      </Heading>
      {open(folder.key) && lines}
    </div>
  );
}

function Heading({
  open,
  onToggle,
  count,
  depth,
  muted,
  problem,
  title,
  children,
}: {
  open: boolean;
  onToggle: () => void;
  count?: number;
  depth: number;
  muted?: boolean;
  /** What is wrong with it, shown as a mark. */
  problem?: string;
  title: string;
  children: ReactNode;
}) {
  return (
    <Button
      variant="ghost"
      size="xs"
      onClick={onToggle}
      title={title}
      aria-expanded={open}
      style={{ paddingLeft: `${0.5 + depth * 0.75}rem` }}
      className={cn(
        "w-full min-w-0 justify-start gap-1 pr-2 hover:bg-sidebar-accent/60",
        muted ? "text-muted-foreground italic" : "text-foreground/80",
      )}
    >
      <ChevronRight className={cn("h-3 w-3 shrink-0 transition-transform", open && "rotate-90")} />
      <span className="truncate">{children}</span>
      {problem !== undefined && <ProblemMark why={problem} />}
      {count !== undefined && <span className="ml-auto shrink-0 text-[0.6875rem] text-muted-foreground">{count}</span>}
    </Button>
  );
}

/** A mark beside a flow or a plan that Check all found something wrong with; the problem in its tooltip. */
export function ProblemMark({ why }: { why: string }) {
  return <span title={why} aria-label={why} className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-rose-500" />;
}
