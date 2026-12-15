import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { cn } from "../../lib/utils";

/** Standard spinning loader icon used across Studio. */
export function Spinner({ className }: { className?: string }) {
  return <Loader2 className={cn("h-3.5 w-3.5 shrink-0 animate-spin", className)} aria-hidden="true" />;
}

/** Formats elapsed milliseconds concisely: `0s`, `4s`, `1m 12s`. */
export function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  if (total < 60) return `${total}s`;
  const mins = Math.floor(total / 60);
  const secs = total % 60;
  return `${mins}m ${String(secs).padStart(2, "0")}s`;
}

/** Live ticking elapsed time while `active` is true; resets whenever `resetKey` changes. */
export function useElapsed(active: boolean, resetKey?: string | number | null): string {
  const [elapsedMs, setElapsedMs] = useState(0);

  useEffect(() => {
    if (!active) {
      setElapsedMs(0);
      return;
    }
    const began = Date.now();
    setElapsedMs(0);
    const id = window.setInterval(() => setElapsedMs(Date.now() - began), 250);
    return () => window.clearInterval(id);
  }, [active, resetKey]);

  return formatElapsed(elapsedMs);
}

/** Determinate (when `total` is known) or indeterminate animated progress bar. */
export function ProgressBar({
  value,
  total,
  className,
}: {
  value?: number;
  total?: number;
  className?: string;
}) {
  const determinate = total !== undefined && total > 0 && value !== undefined;
  const pct = determinate ? Math.min(100, Math.max(6, Math.round((value / total) * 100))) : 0;
  return (
    <div
      role="progressbar"
      aria-valuenow={determinate ? value : undefined}
      aria-valuemax={determinate ? total : undefined}
      className={cn("relative h-1.5 w-full overflow-hidden rounded-full bg-indigo-500/15", className)}
    >
      {determinate ? (
        <div
          className="h-full rounded-full bg-indigo-500 transition-[width] duration-300 ease-out"
          style={{ width: `${pct}%` }}
        />
      ) : (
        <div className="activity-indeterminate-bar h-full w-1/3 rounded-full bg-indigo-500" />
      )}
    </div>
  );
}
