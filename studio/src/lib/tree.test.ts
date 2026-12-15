import { describe, expect, it } from "vitest";
import { commonFolder, folderTree, planGroups, pruned, shortPath } from "./tree";

const plan = (name: string, flows: string[]) => ({ name, flows, environment: null, problem: null });

describe("the flows as a tree", () => {
  const paths = [
    "tests/flows/login.yaml",
    "tests/flows/login-totp.yaml",
    "tests/flows/people_day/day.yaml",
    "tests/flows/people_day/steps/x/y.yaml",
  ];

  it("shows the folders all share once, as the root", () => {
    expect(commonFolder(paths)).toBe("tests/flows");
    expect(commonFolder(["a.yaml", "flows/b.yaml"])).toBe("");
    expect(commonFolder([])).toBe("");
    expect(shortPath("tests/flows/people_day/day.yaml", "tests/flows")).toBe("people_day/day.yaml");
  });

  it("nests folders, and joins one that holds only another", () => {
    const t = folderTree(paths);
    expect(t.name).toBe("tests/flows");
    expect(t.files).toEqual(["tests/flows/login.yaml", "tests/flows/login-totp.yaml"]);
    expect(t.folders.map((f) => f.name)).toEqual(["people_day"]);
    const day = t.folders[0];
    expect(day.files).toEqual(["tests/flows/people_day/day.yaml"]);
    expect(day.folders.map((f) => [f.name, f.key])).toEqual([["steps/x", "tests/flows/people_day/steps/x"]]);
    expect(day.folders[0].files).toEqual(["tests/flows/people_day/steps/x/y.yaml"]);
  });

  it("keeps only what is looked for, and the folders it is in", () => {
    const t = pruned(folderTree(paths), (p) => p.includes("y.yaml"));
    expect(t?.files).toEqual([]);
    expect(t?.folders[0].folders[0].files).toEqual(["tests/flows/people_day/steps/x/y.yaml"]);
    expect(pruned(folderTree(paths), () => false)).toBeNull();
  });

  it("groups by plan, then the flows no plan runs", () => {
    const groups = planGroups(paths, [plan("login", paths.slice(0, 2)), plan("day", [paths[2], paths[0]])]);
    expect(groups.map((g) => [g.name, g.files.length, g.rest ?? false])).toEqual([
      ["login", 2, false],
      ["day", 2, false],
      ["Not in a plan", 1, true],
    ]);
    expect(planGroups(paths, [plan("all", paths)]).map((g) => g.name)).toEqual(["all"]);
  });
});
