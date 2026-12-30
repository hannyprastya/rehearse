import { cn } from "../../lib/utils";

const BLOCKS = [
  "M23.79 0L73.03 0L84.51 21.33L35.28 21.33Z",
  "M59.9 21.33L84.51 21.33L73.03 42.67L48.41 42.67Z",
  "M48.41 42.67L73.03 42.67L84.51 64L59.9 64Z",
  "M11.49 21.33L36.1 21.33L24.62 42.67L0 42.67Z",
  "M23.79 42.67L48.41 42.67L36.92 64L12.31 64Z",
];

export type LogoState = "still" | "busy" | "passed" | "failed";

/** Rehearse's mark: its blocks light one after another while something runs, and say how it ended. */
export function Logo({ state = "still", className }: { state?: LogoState; className?: string }) {
  return (
    <svg viewBox="0 0 84.51 64" aria-hidden="true" data-state={state} className={cn("logo h-4 w-auto shrink-0", className)}>
      {BLOCKS.map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
