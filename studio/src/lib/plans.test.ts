import { describe, expect, it } from "vitest";
import { notInAPlan } from "./plans";

const plan = (name: string, flows: string[]) => ({ name, flows, environment: null, problem: null });

describe("notInAPlan", () => {
  it("keeps the flows no plan holds, in order", () => {
    const flows = ["flows/a.yaml", "flows/login/b.yaml", "flows/c.yaml", "flows/login/d.yaml"];
    const plans = [plan("login", ["flows/login/b.yaml", "flows/login/d.yaml"]), plan("smoke", ["flows/c.yaml"])];
    expect(notInAPlan(flows, plans)).toEqual(["flows/a.yaml"]);
  });

  it("is every flow when there are no plans", () => {
    expect(notInAPlan(["flows/a.yaml"], [])).toEqual(["flows/a.yaml"]);
  });
});
