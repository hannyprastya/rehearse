import { cn } from "../../lib/utils";

const SIGNS: Record<string, string> = {
  passed: "M6 10.4l2.8 2.8L14 7.6",
  failed: "M7 7l6 6M13 7l-6 6",
  warned: "M10 5.8v5M10 14v.1",
};

/** What came of a step: a dot until it runs, a ring that turns while it does, then a sign that draws itself. */
export function Mark({ status, className }: { status?: string; className?: string }) {
  return (
    <svg viewBox="0 0 20 20" role="img" aria-label={status ?? "not run"} data-status={status} className={cn("mark h-3.5 w-3.5 shrink-0", className)}>
      <title>{status ?? "not run"}</title>
      <circle className="mark-ring" cx="10" cy="10" r="8.5" />
      {status && SIGNS[status] && <path key={status} className="mark-sign" pathLength={1} d={SIGNS[status]} />}
    </svg>
  );
}
