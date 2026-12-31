/** What Studio's server answers with, as `rehearse-host` writes it. */

export type Json = string | number | boolean | null | Json[] | { [key: string]: Json };

/** A step, as a flow holds it: one verb, and what may sit beside it. */
export type Step = { [key: string]: Json };

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface FittingStep {
  step: Step;
  /** The argument a person has yet to give. */
  needs?: "to" | "file" | "as";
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
  states: { enabled?: boolean; checked?: boolean; focused?: boolean; selected?: boolean; obscured?: boolean };
  rect: Rect;
  selector: { [key: string]: Json };
  steps: FittingStep[];
}

export interface ScreenView {
  app: string;
  /** The picture's size, which the elements' places are in. */
  width: number;
  height: number;
  elements: ElementView[];
  /** What to give the next look, to be told only of a change. */
  seen: string;
  picture: string | null;
}

export type StepStatus = "passed" | "failed" | "warned" | "skipped";

export interface Failure {
  code: string;
  message: string;
  nearest?: string[];
  /** For an app that never connected: the last lines it said. */
  said?: string[];
}

export interface StepReport {
  step: number;
  status: StepStatus;
  app?: string;
  element?: string;
  failure?: Failure;
  /** The step as the flow should hold it, once it passed. */
  written?: Step | null;
  /** The tap opened a file chooser, which waits: the step that gives it a file, to have in the tap's place. */
  instead?: FittingStep;
}

export type SessionState =
  | { state: "none" }
  | { state: "starting"; flow: string }
  | {
      state: "running";
      flow: string;
      apps: string[];
      platform: string;
      environment: string | null;
      /** Whether an agent may take steps there. */
      agents: boolean;
    }
  | { state: "failed"; flow: string; failure: Failure }
  | { state: "ended"; flow: string };

export interface AiInfo {
  provider: string;
  model: string;
  /** Why there is no model to ask, when there is none. */
  problem: string | null;
  busy: boolean;
}

export interface Environments {
  all: Array<{ name: string; agents: boolean; /** The file of its own it has, if any. */ file: string | null }>;
  /** The one the app starts in; none when there are several and none was chosen. */
  chosen: string | null;
}

export interface StudioInfo {
  version: string;
  session: SessionState;
  flows: string[];
  /** Steps files, which flows call. */
  shared: string[];
  /** Several flows are being run. */
  running: boolean;
  /** Whether the last run starts again when a file it uses is saved. */
  runAgain?: boolean;
  /** The names the workspace's flows and plans give devices: what a run can be told the real device of. */
  deviceNames?: string[];
  environments: Environments;
  /** The workspace's plans, as `rehearse test --plan` runs them. */
  plans?: Plan[];
  ai: AiInfo;
}

/** One of the workspace's plans: named flows, with what they run with. */
export interface Plan {
  name: string;
  /** The flows its button would run: those its tags, and its environment's, let run. */
  flows: string[];
  /** What those tags leave out, a line each. */
  leftOut?: string[];
  /** The environment it runs in, when it names one. */
  environment: string | null;
  /** Why it can't run, when it can't. */
  problem: string | null;
}

export interface FlowText {
  path: string;
  yaml: string;
  version: string;
}

/** A file the workspace is written in: its own, or an environment's. */
export interface WorkspaceFile {
  /** All of them, its own first. */
  files: string[];
  path: string;
  /** Its text; `null` when there is no such file yet. */
  yaml: string | null;
  version: string | null;
  /** Every setting it may hold. */
  settings: Array<{ name: string; detail: string | null }>;
}

export interface Problem {
  line: number | null;
  step: number | null;
  message: string;
}

/** A problem Check all finds, as `rehearse check` says it: the file it is in (none for the
 * workspace's own), the plan it is of, its line when known. */
export interface Found {
  path: string | null;
  plan: string | null;
  line: number | null;
  message: string;
}

export interface Checked {
  problems: Problem[];
  /** Why the flow does not run in the environment chosen, by its tags, when it does not. */
  leftOut: string | null;
  /** With the app started from another flow: whether it serves this one as it is (the same apps,
   * devices, setup and variables). `null` when no app runs, or either flow can't be read. */
  sameSetup?: boolean | null;
}

export interface Words {
  verbs: Array<{ name: string; detail: string | null }>;
  selectorKeys: string[];
  modifiers: string[];
}

export interface LogLine {
  type: "log";
  id: number;
  time: number;
  level: "debug" | "info" | "warning" | "error";
  app: string | null;
  message: string;
}

/** A turn the agent took, or how it ended. */
export interface AgentEvent {
  type: "agent";
  turn?: number;
  text?: string;
  why?: string;
  status?: StepStatus;
  failure?: Failure | null;
  written?: Step | null;
  end?: "done" | "stuck" | "stopped" | "failed";
}

/** How a run of several flows goes. */
export type RunEvent =
  | { type: "run"; state: "started" }
  | {
      type: "run";
      state: "flow";
      file: string;
      /** Once it has ended. */
      status?: "passed" | "failed" | "crashed" | "hung" | "error";
      durationMs?: number;
      message?: string | null;
      /** Which try, from 1, when it starts: a flow that failed runs again as `retries:` allows. */
      attempt?: number;
    }
  | { type: "run"; state: "done"; ran: Ran }
  | { type: "run"; state: "failed"; message: string };

export type FeedEvent = LogLine | AgentEvent | RunEvent | GuideEvent | { type: "session" };

export interface Proposal {
  why: string;
  written?: Step;
  /** Whether it can be run from here: not one that starts a program, calls a server or the like. */
  runs?: boolean;
  text?: string;
  problem?: string;
}

export interface Advice {
  text: string;
  steps: Proposal[];
}

/** What a run of several flows came to. */
export interface Ran {
  run: string;
  passed: number;
  failed: number;
  flaky?: number;
  leftOut: string[];
  /** The guides it wrote, and the videos and PDFs made from them, by their paths in the guides folder. */
  guides?: string[];
  /** What came of making them, a line each. */
  said?: string[];
}

/** A video guide that is written. */
export interface FinishedGuide {
  /** Its folder in the guides folder: `sign-in/en-US`. */
  path: string;
  title: string;
  /** The flow it was made from. */
  file: string;
  locale: string;
  seconds: number;
  /** Whether it has its `guide.mp4`, and not only the page. */
  video: boolean;
}

/** What `guide:` or a step's `show:` says, by its keys. */
export type Says = { [key: string]: Json };

export interface LookedStep {
  n: number;
  words: string;
  /** When it starts, and the moment that shows it best, in seconds. */
  start: number;
  at: number;
  /** It touches an element, so there is something to look at closely, or to say words beside. */
  element: boolean;
  /** Which of its flow's steps it is, from 1; none where that can't be told. */
  step: number | null;
  show: Says;
}

/** A finished guide, as it would look. */
export interface Looked {
  /** Where its page is, on this server. */
  page: string;
  /** The look it comes to; what the flow's own `guide:` says, and the workspace's. */
  look: Says;
  own: Says;
  ours: Says;
  width: number;
  height: number;
  seconds: number;
  steps: LookedStep[];
}

/** How drawing a guide's video goes. */
export type GuideEvent = { type: "guide"; guide: string } & (
  | { state: "started" | "done" | "stopped" }
  | { state: "said"; line: string; wrong: boolean }
  | { state: "failed"; message: string }
);

/** What a run is asked for beside its flows: `rehearse test`'s options. */
export interface RunChoices {
  video?: boolean;
  noAi?: boolean;
  screenshots?: "all" | "failures" | "none";
  retries?: number;
  includeTags?: string[];
  excludeTags?: string[];
  /** As text: a number here can't hold every seed. */
  seed?: string;
  /** The seed of this past run, by its folder. */
  seedOf?: string;
  /** `--var name=value`, a line each: variables for this run, over the workspace's. */
  vars?: string[];
  /** `--platform`: where the flows run, when more than one place could. */
  platform?: string;
  /** `--device name=serial`, a line each: which real device a flow's named one is. */
  devices?: string[];
  guide?: GuideChoice;
}

export type GuideFormat = "md" | "html" | "video" | "pdf";

/** `rehearse guide`'s options. */
export interface GuideChoice {
  format: GuideFormat;
  allSteps?: boolean;
  crop?: boolean;
  locale?: string;
}

/** The devices there are. */
/** How an emulator starts: `rehearse devices start`'s `--read-only`, `--headless` and `--create`. */
export interface StartOptions {
  readOnly?: boolean;
  headless?: boolean;
  create?: boolean;
}

export interface Devices {
  attached: string[];
  /** The Android emulators there are to start. */
  emulators: string[];
  problem: string | null;
  /** What runs that were killed left on devices. */
  left: string[];
}

export interface PastRun {
  run: string;
  time: string;
  platform: string;
  rehearse: string;
  /** As text: a number here can't hold every seed. */
  seed: string;
  passed: number;
  failed: number;
  durationMs: number;
  files: string[];
  session: boolean;
  /** Of those passed, how many failed first and passed when run again. */
  flaky?: number;
  environment?: string;
  /** The plan it ran, when one was. */
  plan?: string;
}

export interface PastStep {
  step: number[];
  verb: string;
  text: string;
  app?: string;
  status?: StepStatus;
  durationMs: number;
  unsettled?: boolean;
  element?: string;
  failure?: Failure;
  screenshot?: string;
  files?: string[];
  logs?: string[];
}

export interface PastFlow {
  index: number;
  name: string;
  file: string;
  status?: "passed" | "failed" | "crashed" | "hung" | "error";
  durationMs: number;
  failure?: Failure;
  steps: PastStep[];
  /** Its videos, by their paths in the run, when it was recorded. */
  videos?: string[];
}

export interface PastRunFull {
  run: string;
  rehearse: string;
  platform: string;
  flows: PastFlow[];
}

export interface FlakyStep {
  file: string;
  flow: string;
  platform: string;
  environment?: string;
  step: number[];
  text: string;
  passed: number;
  failed: number;
  failure: string | null;
  /** The oldest first: whether it passed. */
  results: boolean[];
}
