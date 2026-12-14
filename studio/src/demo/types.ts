export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ElementStates {
  enabled?: boolean;
  checked?: boolean;
  focused?: boolean;
  selected?: boolean;
}

export interface Selector {
  id?: string;
  t?: string;
  text?: string;
  role?: string;
  index?: number;
}

export interface SuggestedStep {
  verb: string;
  label: string;
  yaml: string;
  needsInput?: {
    placeholder: string;
    field: "to" | "as" | "text";
    defaultValue?: string;
  };
}

export interface ElementView {
  ref: string;
  depth: number;
  role: string;
  label?: string;
  value?: string;
  hint?: string;
  id?: string;
  t?: string;
  states: ElementStates;
  rect: Rect;
  actions: string[];
  selector: Selector;
  selectorSummary: string;
  suggestedSteps: SuggestedStep[];
}

export interface ScreenView {
  app: string;
  width: number;
  height: number;
  scale: number;
  settled: boolean;
  screenshotUrl: string;
  elements: ElementView[];
}

export type StepStatus = "passed" | "failed" | "warned" | "skipped";

export interface Failure {
  code: string;
  message: string;
  nearest?: string[];
}

export interface StepReport {
  step: number;
  status: StepStatus;
  durationMs: number;
  app?: string;
  element?: string;
  unsettled?: boolean;
  failure?: Failure;
  changes: string[];
}

export interface StudioInfo {
  mode: "live" | "preview";
  apps: string[];
  platform: string;
  activeFlow: string;
  flows: string[];
  ai: {
    configured: boolean;
    provider?: string;
    model?: string;
    local?: boolean;
    allowCommands?: boolean;
  };
}

export interface LogEntry {
  id: string;
  time: string;
  level: "debug" | "info" | "warning" | "error";
  app?: string;
  step?: number;
  message: string;
}

export interface FlowDiagnostic {
  line: number;
  severity: "error" | "warning";
  message: string;
}

export interface SchemaCompletion {
  verbs: Array<{
    name: string;
    detail: string;
    snippet: string;
  }>;
  selectorKeys: Array<{
    name: string;
    detail: string;
  }>;
}

export interface ProposedStep {
  yaml: string;
  reason: string;
}

export interface AiMessage {
  id: string;
  role: "user" | "assistant" | "agent";
  text: string;
  proposedSteps?: ProposedStep[];
  agentStep?: {
    turn: number;
    yaml: string;
    status: StepStatus | "running";
    durationMs?: number;
  };
  time: string;
}

export interface PastRunSummary {
  run: string;
  time: string;
  platform: string;
  passed: number;
  failed: number;
  durationMs: number;
  rehearse: string;
  seed: number;
}

export interface PastStepDoc {
  step: number[];
  verb: string;
  text: string;
  app?: string;
  status: StepStatus;
  durationMs: number;
  unsettled?: boolean;
  element?: string;
  failure?: Failure;
  screenshotUrl?: string;
  treeLines?: string[];
  logs: string[];
}

export interface PastFlowDoc {
  index: number;
  name: string;
  file: string;
  status: "passed" | "failed" | "crashed" | "hung" | "error";
  durationMs: number;
  steps: PastStepDoc[];
}

export interface PastRunDetail extends PastRunSummary {
  flows: PastFlowDoc[];
}

export interface FlakyStepSummary {
  flowFile: string;
  flowName: string;
  stepText: string;
  passCount: number;
  failCount: number;
  flakinessPct: number;
  lastError?: string;
  recentStatuses: Array<"passed" | "failed">;
}
