import type {
  AiMessage,
  ElementView,
  FlakyStepSummary,
  FlowDiagnostic,
  LogEntry,
  PastRunDetail,
  PastRunSummary,
  SchemaCompletion,
  ScreenView,
  Selector,
  StepReport,
  StudioInfo,
  SuggestedStep,
} from "./types";

/**
 * Interactive local mock of Rehearse's "Shop Till" example app.
 * Automatically used when running `pnpm dev` without a live `rehearse studio` host,
 * so you can inspect and click through every Studio feature right in the browser.
 */

type TillRoute = "signin" | "pos" | "receipt";

interface MockState {
  route: TillRoute;
  pin: string;
  offline: boolean;
  cart: Array<{ name: string; price: number }>;
  activeFlow: string;
  flows: Record<string, string>;
  stepCount: number;
  vars: Record<string, unknown>;
  logs: LogEntry[];
  agentRunning: boolean;
}

const INITIAL_FLOW_YAML = `name: The till sells offline
tags: [smoke, offline]
app: till
vars:
  server: http://localhost:8080
steps:
  - setText: { id: pin, to: "1234" }
  - tap: { t: till.signIn }
  - see: { t: till.pos.title }
`;

const SECOND_FLOW_YAML = `name: Manager approves refund
tags: [approvals]
apps:
  till: till
  manager: manager
steps:
  - on: till
    tap: { id: refund }
  - on: manager
    tap: { t: approvals.approve }
  - on: till
    see: { t: till.refund.done }
`;

function nowTime(): string {
  return new Date().toTimeString().slice(0, 8);
}

function selectorSummary(s: Selector): string {
  if (s.id) return `id: ${s.id}`;
  if (s.t) return `t: ${s.t}`;
  if (s.text) return s.role ? `text: "${s.text}", role: ${s.role}` : `text: "${s.text}"`;
  if (s.role) return `role: ${s.role}`;
  return "";
}

function formatSelectorYaml(s: Selector): string {
  const parts: string[] = [];
  if (s.id) parts.push(`id: ${s.id}`);
  if (s.t) parts.push(`t: ${s.t}`);
  if (s.text) parts.push(`text: ${JSON.stringify(s.text)}`);
  if (s.role) parts.push(`role: ${s.role}`);
  if (s.index !== undefined) parts.push(`index: ${s.index}`);
  return `{ ${parts.join(", ")} }`;
}

function buildSuggestions(role: string, sel: Selector, hint?: string): SuggestedStep[] {
  const selYaml = formatSelectorYaml(sel);
  const inner = selYaml.slice(2, -2);
  const list: SuggestedStep[] = [];

  if (role === "textField") {
    list.push({
      verb: "setText",
      label: "Set text…",
      yaml: `- setText: { ${inner}, to: "1234" }`,
      needsInput: { placeholder: hint || "Text to enter", field: "to", defaultValue: "1234" },
    });
  }
  if (["button", "switch", "checkbox", "link", "list", "textField"].includes(role)) {
    list.push({ verb: "tap", label: "Tap", yaml: `- tap: ${selYaml}` });
  }
  list.push({ verb: "see", label: "Assert visible (see)", yaml: `- see: ${selYaml}` });
  list.push({ verb: "notSee", label: "Assert gone (notSee)", yaml: `- notSee: ${selYaml}` });
  list.push({
    verb: "read",
    label: "Read into variable…",
    yaml: `- read: { ${inner}, as: value }`,
    needsInput: { placeholder: "Variable name (e.g. total)", field: "as", defaultValue: "value" },
  });
  if (role === "button") {
    list.push({ verb: "longPress", label: "Long press", yaml: `- longPress: ${selYaml}` });
  }
  return list;
}

function svgDataUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function renderTillSvg(state: MockState): string {
  const bg = "#0f1219";
  const card = "#181d28";
  const border = "#293042";
  const accent = "#4f46e5";
  const green = "#10b981";
  const amber = "#f59e0b";
  const total = state.cart.reduce((a, b) => a + b.price, 0);

  if (state.route === "signin") {
    const maskedPin = state.pin ? "•".repeat(state.pin.length) : "Enter 4-digit PIN";
    const pinColor = state.pin ? "#f8fafc" : "#64748b";
    return svgDataUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="390" height="720" viewBox="0 0 390 720">
      <rect width="390" height="720" fill="${bg}"/>
      <rect x="0" y="0" width="390" height="54" fill="#131722"/>
      <text x="24" y="34" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="13" font-weight="600">REHEARSE COFFEE TILL · v1.4</text>
      <circle cx="356" cy="28" r="6" fill="${state.offline ? amber : green}"/>
      <rect x="32" y="130" width="326" height="410" rx="18" fill="${card}" stroke="${border}" stroke-width="1.5"/>
      <rect x="163" y="164" width="64" height="64" rx="16" fill="${accent}" fill-opacity="0.18" stroke="${accent}" stroke-width="1.5"/>
      <text x="195" y="205" text-anchor="middle" fill="#a5b4fc" font-family="system-ui,sans-serif" font-size="28" font-weight="700">R</text>
      <text x="195" y="264" text-anchor="middle" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="22" font-weight="700">Staff Sign In</text>
      <text x="195" y="290" text-anchor="middle" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="13">Enter your till PIN to open register</text>
      <text x="58" y="340" fill="#cbd5e1" font-family="system-ui,sans-serif" font-size="12" font-weight="600">PIN</text>
      <rect x="56" y="352" width="278" height="48" rx="10" fill="#0d1017" stroke="#3b455e" stroke-width="1.5"/>
      <text x="72" y="382" fill="${pinColor}" font-family="ui-monospace,monospace" font-size="16">${maskedPin}</text>
      <rect x="56" y="424" width="278" height="48" rx="10" fill="${accent}"/>
      <text x="195" y="454" text-anchor="middle" fill="#ffffff" font-family="system-ui,sans-serif" font-size="15" font-weight="600">Sign in</text>
      <text x="195" y="508" text-anchor="middle" fill="#64748b" font-family="system-ui,sans-serif" font-size="12">Demo PIN: 1234</text>
    </svg>`);
  }

  if (state.route === "pos") {
    const cartCount = state.cart.length;
    return svgDataUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="390" height="720" viewBox="0 0 390 720">
      <rect width="390" height="720" fill="${bg}"/>
      <rect x="0" y="0" width="390" height="64" fill="#131722"/>
      <text x="20" y="40" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="18" font-weight="700">Register #1</text>
      <rect x="266" y="18" width="104" height="28" rx="14" fill="${state.offline ? "#451a03" : "#064e3b"}" stroke="${state.offline ? amber : green}"/>
      <text x="318" y="36" text-anchor="middle" fill="${state.offline ? "#fcd34d" : "#6ee7b7"}" font-family="system-ui,sans-serif" font-size="11" font-weight="600">${state.offline ? "OFFLINE" : "ONLINE"}</text>

      <text x="20" y="96" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="12" font-weight="600">PRODUCTS</text>

      <rect x="20" y="110" width="350" height="72" rx="12" fill="${card}" stroke="${border}"/>
      <text x="38" y="142" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="15" font-weight="600">Coffee beans 250 g</text>
      <text x="38" y="164" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="12">Single origin · Whole bean</text>
      <text x="352" y="152" text-anchor="end" fill="#a5b4fc" font-family="ui-monospace,monospace" font-size="15" font-weight="700">$8.50</text>

      <rect x="20" y="196" width="350" height="72" rx="12" fill="${card}" stroke="${border}"/>
      <text x="38" y="228" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="15" font-weight="600">Oat Flat White</text>
      <text x="38" y="250" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="12">Double shot · 8 oz</text>
      <text x="352" y="238" text-anchor="end" fill="#a5b4fc" font-family="ui-monospace,monospace" font-size="15" font-weight="700">$4.00</text>

      <rect x="20" y="282" width="350" height="72" rx="12" fill="${card}" stroke="${border}"/>
      <text x="38" y="314" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="15" font-weight="600">Almond Croissant</text>
      <text x="38" y="336" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="12">Baked this morning</text>
      <text x="352" y="324" text-anchor="end" fill="#a5b4fc" font-family="ui-monospace,monospace" font-size="15" font-weight="700">$3.75</text>

      <rect x="20" y="456" width="350" height="148" rx="14" fill="#131722" stroke="${border}"/>
      <text x="38" y="486" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="12" font-weight="600">CURRENT ORDER (${cartCount} items)</text>
      <text x="38" y="524" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="15">Total</text>
      <text x="352" y="526" text-anchor="end" fill="#f8fafc" font-family="ui-monospace,monospace" font-size="22" font-weight="700">$${total.toFixed(2)}</text>

      <rect x="38" y="544" width="314" height="46" rx="10" fill="${cartCount > 0 ? accent : "#293042"}"/>
      <text x="195" y="572" text-anchor="middle" fill="${cartCount > 0 ? "#ffffff" : "#64748b"}" font-family="system-ui,sans-serif" font-size="15" font-weight="600">Charge $${total.toFixed(2)}</text>

      <rect x="20" y="628" width="350" height="44" rx="10" fill="${card}" stroke="${border}"/>
      <text x="195" y="655" text-anchor="middle" fill="#cbd5e1" font-family="system-ui,sans-serif" font-size="13" font-weight="600">Sign out</text>
    </svg>`);
  }

  return svgDataUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="390" height="720" viewBox="0 0 390 720">
    <rect width="390" height="720" fill="${bg}"/>
    <rect x="28" y="136" width="334" height="390" rx="18" fill="${card}" stroke="${border}" stroke-width="1.5"/>
    <circle cx="195" cy="212" r="34" fill="${state.offline ? amber : green}" fill-opacity="0.18" stroke="${state.offline ? amber : green}" stroke-width="2"/>
    <text x="195" y="221" text-anchor="middle" fill="${state.offline ? "#fcd34d" : "#6ee7b7"}" font-family="system-ui,sans-serif" font-size="26" font-weight="700">✓</text>
    <text x="195" y="280" text-anchor="middle" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="20" font-weight="700">${state.offline ? "Sale queued offline" : "Sale synced"}</text>
    <text x="195" y="308" text-anchor="middle" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="13">Receipt #ORD-4821 · $${total.toFixed(2)}</text>
    <rect x="56" y="346" width="278" height="44" rx="10" fill="#0d1017" stroke="${border}"/>
    <text x="195" y="373" text-anchor="middle" fill="#a5b4fc" font-family="ui-monospace,monospace" font-size="14">ORD-4821</text>
    <rect x="56" y="424" width="278" height="48" rx="10" fill="${accent}"/>
    <text x="195" y="454" text-anchor="middle" fill="#ffffff" font-family="system-ui,sans-serif" font-size="15" font-weight="600">New sale</text>
  </svg>`);
}

function renderSystemSvg(): string {
  return svgDataUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="390" height="720" viewBox="0 0 390 720">
    <rect width="390" height="720" fill="#07090e"/>
    <rect x="34" y="210" width="322" height="270" rx="22" fill="#1e2433" stroke="#334155" stroke-width="1.5"/>
    <text x="195" y="264" text-anchor="middle" fill="#f8fafc" font-family="system-ui,sans-serif" font-size="17" font-weight="600">Allow Till to take pictures</text>
    <text x="195" y="288" text-anchor="middle" fill="#94a3b8" font-family="system-ui,sans-serif" font-size="13">Android system permission dialog</text>
    <rect x="58" y="324" width="274" height="44" rx="10" fill="#4f46e5"/>
    <text x="195" y="351" text-anchor="middle" fill="#ffffff" font-family="system-ui,sans-serif" font-size="14" font-weight="600">While using the app</text>
    <rect x="58" y="380" width="274" height="44" rx="10" fill="#0f172a" stroke="#334155"/>
    <text x="195" y="407" text-anchor="middle" fill="#cbd5e1" font-family="system-ui,sans-serif" font-size="14">Don't allow</text>
  </svg>`);
}

function makeEl(
  ref: string,
  depth: number,
  role: string,
  rect: { x: number; y: number; width: number; height: number },
  opts: {
    label?: string;
    value?: string;
    hint?: string;
    id?: string;
    t?: string;
    actions?: string[];
    states?: ElementView["states"];
  }
): ElementView {
  const selector: Selector = opts.id
    ? { id: opts.id }
    : opts.t
      ? { t: opts.t }
      : opts.label
        ? { text: opts.label }
        : { role };
  return {
    ref,
    depth,
    role,
    label: opts.label,
    value: opts.value,
    hint: opts.hint,
    id: opts.id,
    t: opts.t,
    states: opts.states ?? { enabled: true },
    rect,
    actions: opts.actions ?? (role === "button" ? ["tap"] : []),
    selector,
    selectorSummary: selectorSummary(selector),
    suggestedSteps: buildSuggestions(role, selector, opts.hint),
  };
}

function buildElements(state: MockState, app: string): ElementView[] {
  if (app === "system") {
    return [
      makeEl("s1", 0, "header", { x: 46, y: 240, width: 298, height: 34 }, { label: "Allow Till to take pictures" }),
      makeEl(
        "s2",
        1,
        "button",
        { x: 58, y: 324, width: 274, height: 44 },
        {
          label: "While using the app",
          id: "com.android.permissioncontroller:id/permission_allow_foreground_only_button",
          actions: ["tap"],
        }
      ),
      makeEl(
        "s3",
        1,
        "button",
        { x: 58, y: 380, width: 274, height: 44 },
        {
          label: "Don't allow",
          id: "com.android.permissioncontroller:id/permission_deny_button",
          actions: ["tap"],
        }
      ),
    ];
  }

  if (state.route === "signin") {
    return [
      makeEl("e1", 0, "header", { x: 95, y: 240, width: 200, height: 34 }, { label: "Staff Sign In", t: "till.signIn.title" }),
      makeEl(
        "e2",
        1,
        "textField",
        { x: 56, y: 352, width: 278, height: 48 },
        {
          label: "PIN",
          id: "pin",
          hint: "Enter 4-digit PIN",
          value: state.pin ? "***" : "",
          actions: ["tap", "setText"],
          states: { enabled: true, focused: true },
        }
      ),
      makeEl(
        "e3",
        1,
        "button",
        { x: 56, y: 424, width: 278, height: 48 },
        {
          label: "Sign in",
          id: "signIn",
          t: "till.signIn",
          actions: ["tap", "longPress"],
        }
      ),
    ];
  }

  if (state.route === "pos") {
    const total = state.cart.reduce((a, b) => a + b.price, 0);
    return [
      makeEl("e10", 0, "header", { x: 18, y: 18, width: 140, height: 32 }, { label: "Register #1", t: "till.pos.title" }),
      makeEl(
        "e11",
        0,
        "switch",
        { x: 266, y: 18, width: 104, height: 28 },
        {
          label: state.offline ? "OFFLINE" : "ONLINE",
          id: "networkBadge",
          states: { enabled: true, checked: state.offline },
          actions: ["tap"],
        }
      ),
      makeEl(
        "e12",
        1,
        "button",
        { x: 20, y: 110, width: 350, height: 72 },
        { label: "Coffee beans 250 g", value: "$8.50", actions: ["tap"] }
      ),
      makeEl(
        "e13",
        1,
        "button",
        { x: 20, y: 196, width: 350, height: 72 },
        { label: "Oat Flat White", value: "$4.00", actions: ["tap"] }
      ),
      makeEl(
        "e14",
        1,
        "button",
        { x: 20, y: 282, width: 350, height: 72 },
        { label: "Almond Croissant", value: "$3.75", actions: ["tap"] }
      ),
      makeEl(
        "e15",
        1,
        "text",
        { x: 240, y: 498, width: 114, height: 34 },
        { label: `$${total.toFixed(2)}`, id: "orderTotal", value: `$${total.toFixed(2)}` }
      ),
      makeEl(
        "e16",
        1,
        "button",
        { x: 38, y: 544, width: 314, height: 46 },
        {
          label: `Charge $${total.toFixed(2)}`,
          id: "pay",
          t: "till.pay",
          actions: ["tap"],
          states: { enabled: state.cart.length > 0 },
        }
      ),
      makeEl(
        "e17",
        1,
        "button",
        { x: 20, y: 628, width: 350, height: 44 },
        { label: "Sign out", id: "signOut", t: "till.signOut", actions: ["tap"] }
      ),
    ];
  }

  return [
    makeEl(
      "e20",
      0,
      "header",
      { x: 64, y: 254, width: 262, height: 34 },
      {
        label: state.offline ? "Sale queued offline" : "Sale synced",
        t: state.offline ? "till.sale.queued" : "till.sale.synced",
      }
    ),
    makeEl("e21", 1, "text", { x: 56, y: 346, width: 278, height: 44 }, { label: "ORD-4821", id: "receiptId", value: "ORD-4821" }),
    makeEl(
      "e22",
      1,
      "button",
      { x: 56, y: 424, width: 278, height: 48 },
      { label: "New sale", id: "newSale", t: "till.newSale", actions: ["tap"] }
    ),
  ];
}

export const SCHEMA_COMPLETION: SchemaCompletion = {
  verbs: [
    { name: "tap", detail: "Tap an element or point", snippet: "tap: { id:  }" },
    { name: "doubleTap", detail: "Double-tap an element", snippet: "doubleTap: { id:  }" },
    { name: "longPress", detail: "Long-press an element", snippet: "longPress: { id:  }" },
    { name: "setText", detail: "Replace a text field's contents", snippet: 'setText: { id: , to: "" }' },
    { name: "type", detail: "Type into the focused field", snippet: 'type: ""' },
    { name: "erase", detail: "Erase characters from focused field", snippet: "erase: 1" },
    { name: "key", detail: "Press a key or shortcut (enter, tab, ctrl+s)", snippet: "key: enter" },
    { name: "see", detail: "Assert an element is visible", snippet: "see: { t:  }" },
    { name: "notSee", detail: "Assert an element is not visible", snippet: "notSee: { id:  }" },
    { name: "read", detail: "Read an element's text into a variable", snippet: "read: { id: , as: value }" },
    { name: "scroll", detail: "Scroll in a direction or until selector", snippet: "scroll: { until: { text: \"\" } }" },
    { name: "swipe", detail: "Swipe by direction or coordinates", snippet: "swipe: { direction: up }" },
    { name: "network", detail: "Switch app network offline or online", snippet: "network: offline" },
    { name: "http", detail: "Make an HTTP request with expect/save", snippet: "http: { get: \"${server}/health\", expect: [{ status: 200 }] }" },
    { name: "ai", detail: "Ask local/configured model to judge screen", snippet: 'ai: { see: "" }' },
    { name: "screenshot", detail: "Capture a named screenshot", snippet: "screenshot: screen" },
    { name: "wait", detail: "Pause for a fixed duration", snippet: "wait: 500ms" },
    { name: "system", detail: "Run a step on the OS outside driver", snippet: "system: { tap: { id:  } }" },
    { name: "launch", detail: "Relaunch the app", snippet: "launch: { clearState: true }" },
    { name: "flow", detail: "Run a shared steps file", snippet: "flow: flows/shared/sign-in.yaml" },
  ],
  selectorKeys: [
    { name: "id", detail: "Stable Semantics(identifier:) or resource-id" },
    { name: "t", detail: "Translation key from app's ARB/JSON files" },
    { name: "text", detail: "Visible label text or /regex/" },
    { name: "role", detail: "button, textField, checkbox, switch, text, header, list..." },
    { name: "value", detail: "Current field/control value" },
    { name: "enabled", detail: "Boolean enabled state" },
    { name: "checked", detail: "Boolean checked state" },
    { name: "focused", detail: "Boolean focused state" },
    { name: "below", detail: "Element positioned below another selector" },
    { name: "above", detail: "Element positioned above another selector" },
    { name: "leftOf", detail: "Element positioned left of another selector" },
    { name: "rightOf", detail: "Element positioned right of another selector" },
    { name: "inside", detail: "Element inside another container selector" },
    { name: "index", detail: "0-based index when several elements match" },
  ],
};

export class MockStudioSession {
  private state: MockState;
  private listeners: Array<(entry: LogEntry) => void> = [];
  private agentAbort = false;

  constructor() {
    this.state = {
      route: "signin",
      pin: "",
      offline: false,
      cart: [],
      activeFlow: "flows/sale-offline.yaml",
      flows: {
        "flows/sale-offline.yaml": INITIAL_FLOW_YAML,
        "flows/manager-refund.yaml": SECOND_FLOW_YAML,
      },
      stepCount: 0,
      vars: {
        server: "http://localhost:8080",
        "rehearse.platform": "macos",
        "env.MANAGER_PASSWORD": "***",
      },
      logs: [
        { id: "l1", time: nowTime(), level: "info", app: "till", message: "Connected inside driver rehearse_driver/0.1 (rehearse/1)" },
        { id: "l2", time: nowTime(), level: "info", message: "Studio preview mode active — click any element on the screen to run & record steps." },
      ],
      agentRunning: false,
    };
  }

  onLog(cb: (entry: LogEntry) => void): () => void {
    this.listeners.push(cb);
    return () => {
      this.listeners = this.listeners.filter((x) => x !== cb);
    };
  }

  private emitLog(level: LogEntry["level"], message: string, app?: string, step?: number) {
    const entry: LogEntry = { id: `log-${Date.now()}-${Math.random()}`, time: nowTime(), level, app, step, message };
    this.state.logs = [...this.state.logs, entry];
    for (const l of this.listeners) l(entry);
  }

  getInfo(): StudioInfo {
    return {
      mode: "preview",
      apps: ["till", "system"],
      platform: "macos (preview)",
      activeFlow: this.state.activeFlow,
      flows: Object.keys(this.state.flows),
      ai: {
        configured: true,
        provider: "ollama",
        model: "qwen2.5-vl (local)",
        local: true,
        allowCommands: false,
      },
    };
  }

  getScreen(app = "till"): ScreenView {
    return {
      app,
      width: 390,
      height: 720,
      scale: 2,
      settled: true,
      screenshotUrl: app === "system" ? renderSystemSvg() : renderTillSvg(this.state),
      elements: buildElements(this.state, app),
    };
  }

  getFlow(path?: string): { path: string; yaml: string } {
    const p = path ?? this.state.activeFlow;
    this.state.activeFlow = p;
    return { path: p, yaml: this.state.flows[p] ?? INITIAL_FLOW_YAML };
  }

  saveFlow(path: string, yaml: string): void {
    this.state.flows[path] = yaml;
    this.emitLog("info", `Saved ${path} (${yaml.split("\n").length} lines)`);
  }

  getLogs(): LogEntry[] {
    return this.state.logs;
  }

  getVars(): Record<string, unknown> {
    return { ...this.state.vars };
  }

  checkFlow(yaml: string): FlowDiagnostic[] {
    const diags: FlowDiagnostic[] = [];
    const lines = yaml.split("\n");
    const knownVerbs = new Set(SCHEMA_COMPLETION.verbs.map((v) => v.name));
    lines.forEach((line, idx) => {
      const m = line.match(/^\s*-\s+([a-zA-Z0-9_]+)\s*:/);
      if (m) {
        const key = m[1];
        if (!knownVerbs.has(key) && !["on", "timeout", "settle", "when", "label", "optional", "say", "show"].includes(key)) {
          diags.push({
            line: idx + 1,
            severity: "error",
            message: `Unknown step verb "${key}". Try tap, setText, see, notSee, read, network, ai, or http.`,
          });
        }
      }
      if (line.includes("{") && !line.includes("}")) {
        diags.push({ line: idx + 1, severity: "error", message: "Unclosed inline YAML map `{`." });
      }
    });
    return diags;
  }

  async restart(): Promise<ScreenView> {
    this.state.route = "signin";
    this.state.pin = "";
    this.state.offline = false;
    this.state.cart = [];
    this.state.stepCount = 0;
    this.emitLog("info", "Session restarted from a fresh state (clearState + launch)", "till");
    return this.getScreen("till");
  }

  async runStep(stepYaml: string, app = "till"): Promise<{ report: StepReport; screen: ScreenView }> {
    await new Promise((r) => setTimeout(r, 180));
    this.state.stepCount += 1;
    const n = this.state.stepCount;
    const clean = stepYaml.replace(/^\s*-\s*/, "").trim();
    const changes: string[] = [];

    if (clean.startsWith("setText:")) {
      const m = clean.match(/to:\s*["']?([^"',}]+)["']?/);
      const val = m ? m[1] : "1234";
      this.state.pin = val;
      this.state.vars.pin = "***";
      changes.push(`~ e2 textField "PIN" id=pin value="***"`);
      this.emitLog("info", `ok #${n} ${clean}`, app, n);
    } else if (clean.startsWith("tap:")) {
      if (clean.includes("signIn") || clean.includes("Sign in")) {
        this.state.route = "pos";
        changes.push(`- e3 button "Sign in" id=signIn`, `+ e10 header "Register #1" t=till.pos.title`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("Coffee beans")) {
        this.state.cart.push({ name: "Coffee beans 250 g", price: 8.5 });
        const total = this.state.cart.reduce((a, b) => a + b.price, 0);
        this.state.vars.orderTotal = `$${total.toFixed(2)}`;
        changes.push(`~ e15 text "$${total.toFixed(2)}" id=orderTotal`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("Oat Flat White")) {
        this.state.cart.push({ name: "Oat Flat White", price: 4.0 });
        const total = this.state.cart.reduce((a, b) => a + b.price, 0);
        this.state.vars.orderTotal = `$${total.toFixed(2)}`;
        changes.push(`~ e15 text "$${total.toFixed(2)}" id=orderTotal`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("Almond Croissant")) {
        this.state.cart.push({ name: "Almond Croissant", price: 3.75 });
        const total = this.state.cart.reduce((a, b) => a + b.price, 0);
        this.state.vars.orderTotal = `$${total.toFixed(2)}`;
        changes.push(`~ e15 text "$${total.toFixed(2)}" id=orderTotal`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("networkBadge")) {
        this.state.offline = !this.state.offline;
        changes.push(`~ e11 switch "${this.state.offline ? "OFFLINE" : "ONLINE"}" id=networkBadge`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("pay") || clean.includes("Charge")) {
        if (this.state.cart.length === 0) {
          const failure = { code: "check_failed", message: "Charge button is disabled (cart is empty). Add an item first." };
          this.emitLog("error", `failed #${n} ${clean}: ${failure.message}`, app, n);
          return {
            report: { step: n, status: "failed", durationMs: 210, app, failure, changes: [] },
            screen: this.getScreen(app),
          };
        }
        this.state.route = "receipt";
        this.state.vars.receiptId = "ORD-4821";
        changes.push(`+ e20 header "${this.state.offline ? "Sale queued offline" : "Sale synced"}"`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("newSale") || clean.includes("New sale")) {
        this.state.cart = [];
        this.state.route = "pos";
        changes.push(`+ e10 header "Register #1" t=till.pos.title`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else if (clean.includes("signOut") || clean.includes("Sign out")) {
        this.state.route = "signin";
        this.state.pin = "";
        this.state.cart = [];
        changes.push(`+ e1 header "Staff Sign In"`);
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      } else {
        this.emitLog("info", `ok #${n} ${clean}`, app, n);
      }
    } else if (clean.startsWith("network:")) {
      this.state.offline = clean.includes("offline");
      this.emitLog("info", `ok #${n} ${clean} (driver socket gate ${this.state.offline ? "closed" : "open"})`, app, n);
    } else if (clean.startsWith("read:")) {
      const m = clean.match(/as:\s*([a-zA-Z0-9_]+)/);
      const varName = m ? m[1] : "value";
      const val = this.state.route === "receipt" ? "ORD-4821" : `$${this.state.cart.reduce((a, b) => a + b.price, 0).toFixed(2)}`;
      this.state.vars[varName] = val;
      this.emitLog("info", `ok #${n} ${clean} => ${varName}=${JSON.stringify(val)}`, app, n);
    } else {
      this.emitLog("info", `ok #${n} ${clean}`, app, n);
    }

    return {
      report: {
        step: n,
        status: "passed",
        durationMs: 140 + Math.floor(Math.random() * 140),
        app,
        changes,
      },
      screen: this.getScreen(app),
    };
  }

  async aiChat(prompt: string): Promise<AiMessage> {
    await new Promise((r) => setTimeout(r, 420));
    const lower = prompt.toLowerCase();

    if (lower.includes("offline") || lower.includes("sale") || lower.includes("cart")) {
      return {
        id: `ai-${Date.now()}`,
        role: "assistant",
        time: nowTime(),
        text: "Based on the current screen tree, here are stable steps using `id:` and `t:` selectors to add Coffee beans, switch offline, and complete the sale:",
        proposedSteps: [
          { yaml: `- tap: { text: "Coffee beans 250 g" }`, reason: "Adds Coffee beans ($8.50) to the current order" },
          { yaml: `- network: offline`, reason: "Cuts app HTTP via rehearse_driver socket gate" },
          { yaml: `- tap: { id: pay }`, reason: "Taps the Charge button using its stable Semantics id" },
          { yaml: `- see: { t: till.sale.queued }`, reason: "Verifies offline queue confirmation by translation key" },
        ],
      };
    }

    if (this.state.route === "signin") {
      return {
        id: `ai-${Date.now()}`,
        role: "assistant",
        time: nowTime(),
        text: "You're currently on the **Staff Sign In** screen (`e2 id=pin`, `e3 id=signIn`). Here are the recommended steps to sign in:",
        proposedSteps: [
          { yaml: `- setText: { id: pin, to: "1234" }`, reason: "Fills the PIN field via stable id=pin" },
          { yaml: `- tap: { t: till.signIn }`, reason: "Submits sign-in via translation key till.signIn" },
          { yaml: `- see: { t: till.pos.title }`, reason: "Waits for Register #1 to settle" },
        ],
      };
    }

    return {
      id: `ai-${Date.now()}`,
      role: "assistant",
      time: nowTime(),
      text: `Looking at the current **${this.state.route}** screen, I recommend asserting the visible state with stable selectors:`,
      proposedSteps:
        this.state.route === "pos"
          ? [
              { yaml: `- see: { id: orderTotal }`, reason: "Confirms the order total is rendered" },
              { yaml: `- read: { id: orderTotal, as: total }`, reason: "Captures current total into ${total}" },
            ]
          : [
              { yaml: `- read: { id: receiptId, as: orderId }`, reason: "Captures receipt number into ${orderId}" },
              { yaml: `- tap: { id: newSale }`, reason: "Returns to the register for the next sale" },
            ],
    };
  }

  async runAgent(
    goal: string,
    onTurn: (msg: AiMessage, screen: ScreenView, appendedYaml?: string) => void
  ): Promise<void> {
    this.agentAbort = false;
    this.state.agentRunning = true;
    const plan: Array<{ thought: string; yaml: string }> =
      this.state.route === "signin"
        ? [
            { thought: "Entering staff PIN into id=pin", yaml: `- setText: { id: pin, to: "1234" }` },
            { thought: "Tapping Sign in button (t=till.signIn)", yaml: `- tap: { t: till.signIn }` },
            { thought: "Adding Coffee beans 250 g to the order", yaml: `- tap: { text: "Coffee beans 250 g" }` },
            { thought: "Switching app network offline", yaml: `- network: offline` },
            { thought: "Completing checkout via id=pay", yaml: `- tap: { id: pay }` },
            { thought: "Verifying queued offline receipt", yaml: `- see: { t: till.sale.queued }` },
          ]
        : [
            { thought: "Adding Oat Flat White to the order", yaml: `- tap: { text: "Oat Flat White" }` },
            { thought: "Completing checkout via id=pay", yaml: `- tap: { id: pay }` },
            { thought: "Reading receipt number into ${orderId}", yaml: `- read: { id: receiptId, as: orderId }` },
          ];

    this.emitLog("info", `AI Agent started (local · qwen2.5-vl): "${goal}"`);
    for (let i = 0; i < plan.length; i++) {
      if (this.agentAbort) {
        onTurn(
          { id: `ag-stop-${Date.now()}`, role: "agent", time: nowTime(), text: "Agent stopped by user." },
          this.getScreen("till")
        );
        break;
      }
      const item = plan[i];
      await new Promise((r) => setTimeout(r, 520));
      if (this.agentAbort) break;
      const { report, screen } = await this.runStep(item.yaml, "till");
      onTurn(
        {
          id: `ag-${Date.now()}-${i}`,
          role: "agent",
          time: nowTime(),
          text: item.thought,
          agentStep: {
            turn: i + 1,
            yaml: item.yaml,
            status: report.status,
            durationMs: report.durationMs,
          },
        },
        screen,
        report.status === "passed" ? item.yaml : undefined
      );
    }
    this.state.agentRunning = false;
  }

  stopAgent(): void {
    this.agentAbort = true;
    this.state.agentRunning = false;
    this.emitLog("warning", "AI Agent stop requested");
  }

  getPastRuns(): PastRunSummary[] {
    return [
      {
        run: "2026-12-14_06-05-12",
        time: "2026-12-14 06:05:12",
        platform: "android",
        passed: 2,
        failed: 1,
        durationMs: 14280,
        rehearse: "0.3.0-dev",
        seed: 4829104,
      },
      {
        run: "2026-12-13_21-40-08",
        time: "2026-12-13 21:40:08",
        platform: "macos",
        passed: 3,
        failed: 0,
        durationMs: 8910,
        rehearse: "0.3.0-dev",
        seed: 912041,
      },
      {
        run: "2026-12-13_18-12-44",
        time: "2026-12-13 18:12:44",
        platform: "android",
        passed: 2,
        failed: 1,
        durationMs: 16420,
        rehearse: "0.3.0-dev",
        seed: 331044,
      },
    ];
  }

  getPastRunDetail(runId: string): PastRunDetail {
    const summary = this.getPastRuns().find((r) => r.run === runId) ?? this.getPastRuns()[0];
    const isFailed = summary.failed > 0;
    const posShot = renderTillSvg({ ...this.state, route: "pos", cart: [{ name: "Coffee beans 250 g", price: 8.5 }], offline: true });
    const receiptShot = renderTillSvg({ ...this.state, route: "receipt", cart: [{ name: "Coffee beans 250 g", price: 8.5 }], offline: true });

    return {
      ...summary,
      flows: [
        {
          index: 1,
          name: "The till sells offline",
          file: "flows/sale-offline.yaml",
          status: isFailed ? "failed" : "passed",
          durationMs: 6420,
          steps: [
            {
              step: [1],
              verb: "setText",
              text: 'setText: { id: pin, to: "***" }',
              app: "till",
              status: "passed",
              durationMs: 412,
              element: 'textField "PIN" id=pin',
              screenshotUrl: renderTillSvg({ ...this.state, route: "signin", pin: "1234" }),
              treeLines: ['e1 header "Staff Sign In"', 'e2 textField "PIN" id=pin value="***"', 'e3 button "Sign in" id=signIn t=till.signIn'],
              logs: ["[till] PIN input accepted"],
            },
            {
              step: [2],
              verb: "tap",
              text: "tap: { t: till.signIn }",
              app: "till",
              status: "passed",
              durationMs: 318,
              element: 'button "Sign in" id=signIn t=till.signIn',
              screenshotUrl: posShot,
              treeLines: ['e10 header "Register #1" t=till.pos.title', 'e12 button "Coffee beans 250 g"', 'e16 button "Charge $8.50" id=pay'],
              logs: ["[till] Navigating to /register"],
            },
            {
              step: [3],
              verb: "see",
              text: "see: { t: till.sale.synced }",
              app: "till",
              status: isFailed ? "failed" : "passed",
              durationMs: isFailed ? 10012 : 480,
              unsettled: isFailed,
              screenshotUrl: receiptShot,
              treeLines: ['e20 header "Sale queued offline" t=till.sale.queued', 'e21 text "ORD-4821" id=receiptId'],
              failure: isFailed
                ? {
                    code: "no_match",
                    message: 'Selector { t: "till.sale.synced" } ("Sale synced") matched nothing within 10s.',
                    nearest: ['e20 header "Sale queued offline" t=till.sale.queued'],
                  }
                : undefined,
              logs: isFailed ? ["[till] Sync worker retry #1 (timeout 10s)"] : ["[till] Synced ORD-4821 in 210ms"],
            },
          ],
        },
        {
          index: 2,
          name: "Manager approves refund",
          file: "flows/manager-refund.yaml",
          status: "passed",
          durationMs: 4120,
          steps: [
            {
              step: [1],
              verb: "tap",
              text: "tap: { id: refund }",
              app: "till",
              status: "passed",
              durationMs: 265,
              logs: [],
            },
            {
              step: [2],
              verb: "tap",
              text: "tap: { t: approvals.approve }",
              app: "manager",
              status: "passed",
              durationMs: 540,
              logs: ["[manager] Approved refund #R-91"],
            },
          ],
        },
      ],
    };
  }

  getFlakySteps(): FlakyStepSummary[] {
    return [
      {
        flowFile: "flows/sale-offline.yaml",
        flowName: "The till sells offline",
        stepText: "see: { t: till.sale.synced }",
        passCount: 6,
        failCount: 4,
        flakinessPct: 40,
        lastError: 'no_match: Selector { t: "till.sale.synced" } matched nothing within 10s (nearest: "Sale queued offline")',
        recentStatuses: ["passed", "failed", "passed", "passed", "failed", "passed", "failed", "passed", "passed", "failed"],
      },
      {
        flowFile: "flows/manager-refund.yaml",
        flowName: "Manager approves refund",
        stepText: "tap: { t: approvals.approve }",
        passCount: 9,
        failCount: 1,
        flakinessPct: 10,
        lastError: "unsettled: dialog animation still running after 2s settle budget",
        recentStatuses: ["passed", "passed", "passed", "failed", "passed", "passed", "passed", "passed", "passed", "passed"],
      },
    ];
  }
}
