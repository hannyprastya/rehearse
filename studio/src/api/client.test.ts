import { afterEach, expect, it, vi } from "vitest";
import { live } from "./client";
import type { FeedEvent } from "./types";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const log = (id: number) => `data: ${JSON.stringify({ type: "log", id, message: `line ${id}` })}\n\n`;

it("takes the line up again when it is lost, and tells each line once", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  const answers: Array<() => Promise<Response>> = [
    async () => new Response(log(1) + log(2)),
    async () => Promise.reject(new TypeError("asleep")),
    // The server goes on, and gives its whole log again.
    async () => new Response(log(1) + log(2) + log(3)),
  ];
  vi.stubGlobal("fetch", () => (answers.shift() ?? (() => Promise.reject(new TypeError("stopped"))))());
  const told: FeedEvent[] = [];
  const online: boolean[] = [];
  const stop = live("token").follow((e) => told.push(e), (there) => online.push(there));
  await vi.advanceTimersByTimeAsync(2500);
  expect(told.flatMap((e) => (e.type === "log" ? [e.id] : []))).toEqual([1, 2, 3]);
  expect(online).toEqual([true, true]);
  await vi.advanceTimersByTimeAsync(5000);
  expect(online).toEqual([true, true, false]);
  stop();
});
