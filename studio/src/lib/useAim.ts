import { useEffect, useMemo, useState } from "react";
import type { Studio, StepResult } from "../useStudio";
import { aimOf, type Aim } from "./aim";

export interface AimNow extends Aim {
  index: number;
  status: StepResult["status"];
}

/** The element the running step is for, and for a moment after it what the step came to. */
export function useAim({ results, screen, words }: Studio): AimNow | null {
  const running = Object.keys(results).find((i) => results[Number(i)].status === "running");
  const [last, setLast] = useState<number | null>(null);
  useEffect(() => {
    if (running !== undefined) return setLast(Number(running));
    const t = window.setTimeout(() => setLast(null), 900);
    return () => window.clearTimeout(t);
  }, [running]);
  const at = last === null ? undefined : results[last];
  const text = at?.text;
  const aim = useMemo(() => (text === undefined ? null : aimOf(text, screen, words?.selectorKeys ?? [])), [text, screen, words]);
  return aim && at && last !== null ? { ...aim, index: last, status: at.status } : null;
}

/** A value for a moment after it comes, then none. */
export function useBriefly<T>(value: T | null, ms: number): T | null {
  const [shown, setShown] = useState<T | null>(null);
  useEffect(() => {
    setShown(value);
    if (value === null) return;
    const t = window.setTimeout(() => setShown(null), ms);
    return () => window.clearTimeout(t);
  }, [value, ms]);
  return shown;
}
