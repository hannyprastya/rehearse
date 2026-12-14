import { describe, expect, it } from "vitest";
import { addEnvironment, addSetting, addStep, hasKey, newFlow, stepsOf, withArgument, writeStep } from "./yaml";

const FLOW = `# a comment
name: Sign in
app:
  web: site
  driver: outside
steps:
  - tap: { id: a } # beside it
  # over the next
  - setText:
      id: pin
      to: "1234"
    timeout: 20s
  - repeat:
      times: 2
      steps:
        - tap: { id: inner }
        - see: { id: x }

  - see: { text: "- not a step" }
teardown:
  - run: [cleanup]
`;

describe("stepsOf", () => {
  it("finds the flow's own steps, whole, and no others", () => {
    const steps = stepsOf(FLOW);
    expect(steps.map((s) => s.text.split("\n")[0])).toEqual([
      "tap: { id: a }",
      "setText:",
      "repeat:",
      'see: { text: "- not a step" }',
    ]);
    expect(steps[1].text).toBe('setText:\n  id: pin\n  to: "1234"\ntimeout: 20s');
    expect(steps[2].text).toBe("repeat:\n  times: 2\n  steps:\n    - tap: { id: inner }\n    - see: { id: x }");
    expect(steps.map((s) => s.line)).toEqual([7, 9, 13, 19]);
  });

  it("finds steps written at the margin, and none where there are none", () => {
    expect(stepsOf("name: x\nsteps:\n- tap: { id: a }\n- wait: 1s\n").map((s) => s.text)).toEqual([
      "tap: { id: a }",
      "wait: 1s",
    ]);
    expect(stepsOf("name: x\nsteps:\n")).toEqual([]);
    expect(stepsOf("name: x\nsteps: []\n")).toEqual([]);
    expect(stepsOf("")).toEqual([]);
  });
});

describe("addStep", () => {
  it("adds after the last step, not in the teardown", () => {
    const r = addStep(FLOW, "tap: { id: new }");
    expect(r.index).toBe(4);
    expect(stepsOf(r.text)[4].text).toBe("tap: { id: new }");
    expect(r.text).toContain('  - tap: { id: new }\nteardown:\n  - run: [cleanup]\n');
    expect(r.text.replace("  - tap: { id: new }\n", "")).toBe(FLOW);
  });

  it("keeps the indent the steps have, and a step's own lines", () => {
    const r = addStep("name: x\nsteps:\n- wait: 1s", "on: till\ntap: { id: a }");
    expect(r.text).toBe("name: x\nsteps:\n- wait: 1s\n- on: till\n  tap: { id: a }");
    expect(stepsOf(r.text)[1].text).toBe("on: till\ntap: { id: a }");
  });

  it("starts the list where there is none", () => {
    for (const none of ["name: x\nsteps:\nteardown:\n  - stop:\n", "name: x\nsteps: []\nteardown:\n  - stop:\n"]) {
      const r = addStep(none, "wait: 1s");
      expect(r.text).toBe("name: x\nsteps:\n  - wait: 1s\nteardown:\n  - stop:\n");
    }
    expect(addStep("name: x\n", "wait: 1s").text).toBe("name: x\nsteps:\n  - wait: 1s\n");
    expect(addStep("name: x\nsteps:\n", "wait: 1s").text).toBe("name: x\nsteps:\n  - wait: 1s\n");
  });

  it("says so where it can't", () => {
    expect(() => addStep("name: x\nsteps: [{ wait: 1s }]\n", "wait: 1s")).toThrow(/one line/);
  });
});

describe("writeStep", () => {
  it("writes a step as a person would", () => {
    expect(writeStep({ tap: { id: "pay" } })).toBe("tap: { id: pay }");
    expect(writeStep({ setText: { id: "pin", to: "1234" } })).toBe('setText: { id: pin, to: "1234" }');
    expect(writeStep({ see: { text: "Total: 5" }, on: "till", timeout: "20s" })).toBe(
      'on: till\nsee: { text: "Total: 5" }\ntimeout: "20s"',
    );
    expect(writeStep({ see: { text: "no", index: 1 } })).toBe('see: { text: "no", index: 1 }');
    expect(writeStep({ system: { tap: { text: "Allow" } } })).toBe("system: { tap: { text: Allow } }");
    expect(writeStep({ hideKeyboard: null })).toBe("hideKeyboard:");
    expect(writeStep({ see: { text: 'say "hi"\n- x' } })).toBe('see: { text: "say \\"hi\\"\\n- x" }');
  });

  it("puts in the argument a step lacks, a system step's too", () => {
    const step = { system: { setText: { id: "a", to: "" } } };
    expect(withArgument(step, "to", "x y")).toEqual({ system: { setText: { id: "a", to: "x y" } } });
    expect(step.system.setText.to).toBe("");
  });
});

describe("newFlow", () => {
  it("keeps what a session needs and none of the steps", () => {
    expect(newFlow(FLOW, "Sign out: again")).toBe(
      'name: "Sign out: again"\napp:\n  web: site\n  driver: outside\nsteps:\n',
    );
  });
});

describe("addSetting", () => {
  it("adds one at the end, and finds one that is there", () => {
    const text = "# mine\nname: shop\nenv: [A] # beside it\n";
    expect(addSetting(text, "platform", "platform: web")).toEqual({ text: `${text}platform: web\n`, line: 4 });
    expect(addSetting(text, "env", "env: []")).toEqual({ text, line: 3 });
    expect(addSetting("", "name", "name: x")).toEqual({ text: "name: x\n", line: 1 });
    expect(hasKey("apps:\n  name: {}\n", "name")).toBe(false);
  });
});

describe("addEnvironment", () => {
  it("copies the first one, after the last, so its variables are there to change", () => {
    const text =
      "name: x\nenvironments:\n  dev:\n    vars: { site: a } # here\n  stg:\n    vars:\n      site: b\n      email: c\napps: {}\n";
    expect(addEnvironment(text, "prod")).toBe(
      text.replace("apps:", "  prod:\n    vars: { site: a }\napps:"),
    );
  });

  it("starts them where there are none", () => {
    const first = "environments:\n  dev:\n    vars:\n      site: https://example.com\n";
    expect(addEnvironment("name: x\n", "dev")).toBe(`name: x\n${first}`);
    expect(addEnvironment("environments: {}\n", "dev")).toBe(first);
    expect(addEnvironment("environments:\n", "dev")).toBe(first);
    expect(() => addEnvironment("environments: { a: {} }\n", "dev")).toThrow(/one line/);
  });
});
