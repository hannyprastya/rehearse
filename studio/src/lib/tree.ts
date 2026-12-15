/** The sidebar's flows as a tree: by folder, or by the workspace's plans. */
import type { Plan } from "../api/types";
import { notInAPlan } from "./plans";

export interface Folder {
  /** Its path from the workspace's folder, with `/` between parts: what it is told apart by. */
  key: string;
  /** Its name, or several names joined where a folder holds only one other. */
  name: string;
  folders: Folder[];
  /** Its flows' paths, in the order given. */
  files: string[];
}

/** A plan's flows, or those no plan runs. */
export interface Group {
  key: string;
  name: string;
  files: string[];
  /** The group of the flows no plan runs. */
  rest?: boolean;
}

/** The folders every path starts with: shown once, as the tree's root, not on every line. */
export function commonFolder(paths: string[]): string {
  if (paths.length === 0) return "";
  const parts = paths.map((p) => p.split("/").slice(0, -1));
  const first = parts[0];
  let n = 0;
  while (n < first.length && parts.every((p) => p[n] === first[n])) n++;
  return first.slice(0, n).join("/");
}

/** A path without the folders all start with. */
export function shortPath(path: string, root: string): string {
  return root && path.startsWith(`${root}/`) ? path.slice(root.length + 1) : path;
}

/** The paths as nested folders under `root`, which every one starts with. A folder that holds
 * only one other folder and no flow is shown joined with it (`a/b`), as editors do. */
export function folderTree(paths: string[], root = commonFolder(paths)): Folder {
  const top: Folder = { key: root, name: root, folders: [], files: [] };
  for (const p of paths) {
    let at = top;
    const parts = shortPath(p, root).split("/").slice(0, -1);
    let key = root;
    for (const part of parts) {
      key = key ? `${key}/${part}` : part;
      let next = at.folders.find((f) => f.key === key);
      if (!next) {
        next = { key, name: part, folders: [], files: [] };
        at.folders.push(next);
      }
      at = next;
    }
    at.files.push(p);
  }
  const join = (f: Folder): Folder => {
    let only = f;
    let name = f.name;
    while (only.files.length === 0 && only.folders.length === 1) {
      only = only.folders[0];
      name = `${name}/${only.name}`;
    }
    return { ...only, name, folders: only.folders.map(join) };
  };
  return { ...top, folders: top.folders.map(join) };
}

/** The flows by plan, a group each, then those no plan runs. A flow in several plans is in each. */
export function planGroups(paths: string[], plans: Plan[]): Group[] {
  const groups: Group[] = plans.map((p) => ({ key: `plan:${p.name}`, name: p.name, files: p.flows }));
  const rest = notInAPlan(paths, plans);
  if (rest.length > 0) groups.push({ key: "plan:", name: "Not in a plan", files: rest, rest: true });
  return groups;
}

/** The tree with only the flows whose path holds `find`, and the folders that hold them. */
export function pruned(folder: Folder, keep: (path: string) => boolean): Folder | null {
  const folders = folder.folders.map((f) => pruned(f, keep)).filter((f): f is Folder => f !== null);
  const files = folder.files.filter(keep);
  return folders.length === 0 && files.length === 0 ? null : { ...folder, folders, files };
}
