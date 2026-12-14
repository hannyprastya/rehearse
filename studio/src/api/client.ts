import { MockStudioSession, SCHEMA_COMPLETION } from "./mockSession";
import type {
  AiMessage,
  FlakyStepSummary,
  FlowDiagnostic,
  LogEntry,
  PastRunDetail,
  PastRunSummary,
  SchemaCompletion,
  ScreenView,
  StepReport,
  StudioInfo,
} from "./types";

/**
 * Extracts the 256-bit session token from `#token=...` on startup and
 * immediately removes it from the address bar via history.replaceState.
 */
function bootstrapToken(): string | null {
  const hash = window.location.hash;
  if (!hash) return null;
  const params = new URLSearchParams(hash.slice(1));
  const token = params.get("token");
  if (token) {
    window.history.replaceState(null, "", window.location.pathname + window.location.search);
  }
  return token;
}

const SESSION_TOKEN = bootstrapToken();

export interface StudioClient {
  isPreview: boolean;
  getInfo(): Promise<StudioInfo>;
  getScreen(app?: string): Promise<ScreenView>;
  getSchema(): Promise<SchemaCompletion>;
  getFlow(path?: string): Promise<{ path: string; yaml: string }>;
  saveFlow(path: string, yaml: string): Promise<void>;
  checkFlow(yaml: string): Promise<FlowDiagnostic[]>;
  runStep(stepYaml: string, app?: string): Promise<{ report: StepReport; screen: ScreenView }>;
  restart(): Promise<ScreenView>;
  getLogs(): Promise<LogEntry[]>;
  getVars(): Promise<Record<string, unknown>>;
  subscribeLogs(cb: (entry: LogEntry) => void): () => void;
  aiChat(prompt: string, flowYaml: string): Promise<AiMessage>;
  runAgent(
    goal: string,
    onTurn: (msg: AiMessage, screen: ScreenView, appendedYaml?: string) => void
  ): Promise<void>;
  stopAgent(): Promise<void>;
  getPastRuns(): Promise<PastRunSummary[]>;
  getPastRunDetail(runId: string): Promise<PastRunDetail>;
  getFlakySteps(): Promise<FlakyStepSummary[]>;
}

async function apiFetch<T>(path: string, init?: RequestInit): Promise<T> {
  const headers = new Headers(init?.headers);
  if (SESSION_TOKEN) {
    headers.set("X-Rehearse-Token", SESSION_TOKEN);
  }
  if (init?.body && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const res = await fetch(path, { ...init, headers });
  if (!res.ok) {
    const text = await res.text();
    throw new Error(text || `HTTP ${res.status}`);
  }
  return (await res.json()) as T;
}

export async function createStudioClient(): Promise<StudioClient> {
  // If we were opened by `rehearse studio` with a token, talk to the live Rust host.
  if (SESSION_TOKEN) {
    try {
      await apiFetch<StudioInfo>("/api/info");
      return createLiveClient();
    } catch {
      // Fall through to preview mock if backend is unreachable.
    }
  }
  return createMockClient();
}

function createLiveClient(): StudioClient {
  return {
    isPreview: false,
    getInfo: () => apiFetch<StudioInfo>("/api/info"),
    getScreen: (app) => apiFetch<ScreenView>(`/api/screen${app ? `?app=${encodeURIComponent(app)}` : ""}`),
    getSchema: () => apiFetch<SchemaCompletion>("/api/schema"),
    getFlow: (path) => apiFetch<{ path: string; yaml: string }>(`/api/flow${path ? `?path=${encodeURIComponent(path)}` : ""}`),
    saveFlow: async (path, yaml) => {
      await apiFetch("/api/flow", { method: "PUT", body: JSON.stringify({ path, yaml }) });
    },
    checkFlow: (yaml) => apiFetch<FlowDiagnostic[]>("/api/flow/check", { method: "POST", body: JSON.stringify({ yaml }) }),
    runStep: (step, app) => apiFetch("/api/step", { method: "POST", body: JSON.stringify({ step, app }) }),
    restart: () => apiFetch<ScreenView>("/api/session/restart", { method: "POST" }),
    getLogs: () => apiFetch<LogEntry[]>("/api/logs"),
    getVars: () => apiFetch<Record<string, unknown>>("/api/vars"),
    subscribeLogs(cb) {
      const controller = new AbortController();
      void (async () => {
        try {
          const res = await fetch("/api/events", {
            headers: SESSION_TOKEN ? { "X-Rehearse-Token": SESSION_TOKEN } : {},
            signal: controller.signal,
          });
          const reader = res.body?.getReader();
          if (!reader) return;
          const decoder = new TextDecoder();
          let buf = "";
          while (true) {
            const { value, done } = await reader.read();
            if (done) break;
            buf += decoder.decode(value, { stream: true });
            const chunks = buf.split("\n\n");
            buf = chunks.pop() ?? "";
            for (const chunk of chunks) {
              const dataLine = chunk.split("\n").find((l) => l.startsWith("data:"));
              if (dataLine) {
                try {
                  cb(JSON.parse(dataLine.slice(5).trim()) as LogEntry);
                } catch {
                  // Ignore non-log SSE events here.
                }
              }
            }
          }
        } catch {
          // Stream closed or aborted.
        }
      })();
      return () => controller.abort();
    },
    aiChat: (prompt, flowYaml) =>
      apiFetch<AiMessage>("/api/ai/chat", { method: "POST", body: JSON.stringify({ prompt, flowYaml }) }),
    runAgent: async (goal) => {
      await apiFetch("/api/ai/agent/start", { method: "POST", body: JSON.stringify({ goal }) });
    },
    stopAgent: async () => {
      await apiFetch("/api/ai/agent/stop", { method: "POST" });
    },
    getPastRuns: () => apiFetch<PastRunSummary[]>("/api/runs"),
    getPastRunDetail: (runId) => apiFetch<PastRunDetail>(`/api/runs/${encodeURIComponent(runId)}`),
    getFlakySteps: () => apiFetch<FlakyStepSummary[]>("/api/history/flows"),
  };
}

function createMockClient(): StudioClient {
  const mock = new MockStudioSession();
  return {
    isPreview: true,
    getInfo: async () => mock.getInfo(),
    getScreen: async (app) => mock.getScreen(app),
    getSchema: async () => SCHEMA_COMPLETION,
    getFlow: async (path) => mock.getFlow(path),
    saveFlow: async (path, yaml) => mock.saveFlow(path, yaml),
    checkFlow: async (yaml) => mock.checkFlow(yaml),
    runStep: (stepYaml, app) => mock.runStep(stepYaml, app),
    restart: () => mock.restart(),
    getLogs: async () => mock.getLogs(),
    getVars: async () => mock.getVars(),
    subscribeLogs: (cb) => mock.onLog(cb),
    aiChat: (prompt) => mock.aiChat(prompt),
    runAgent: (goal, onTurn) => mock.runAgent(goal, onTurn),
    stopAgent: async () => mock.stopAgent(),
    getPastRuns: async () => mock.getPastRuns(),
    getPastRunDetail: async (runId) => mock.getPastRunDetail(runId),
    getFlakySteps: async () => mock.getFlakySteps(),
  };
}
