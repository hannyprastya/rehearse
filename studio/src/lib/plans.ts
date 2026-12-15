import type { Plan } from "../api/types";

/** The flows no plan runs, in the order given: those no plan's Run button reaches. */
export function notInAPlan(flows: string[], plans: Plan[]): string[] {
  const planned = new Set(plans.flatMap((p) => p.flows));
  return flows.filter((f) => !planned.has(f));
}
