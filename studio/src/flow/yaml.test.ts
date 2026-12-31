import { describe, expect, it } from "vitest";
import {
  addEnvironment,
  addSecret,
  addSetting,
  addStep,
  hasKey,
  hasSelector,
  insertStep,
  moveStep,
  newFlow,
  removeSteps,
  replaceStep,
  setUnder,
  stepsFile,
  stepsOf,
  withArgument,
  withSelector,
  writeStep,
} from "./yaml";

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
      'on: till\nsee: { text: "Total: 5" }\ntimeout: 20s',
    );
    expect(writeStep({ see: { text: "no", index: 1 } })).toBe('see: { text: "no", index: 1 }');
    expect(writeStep({ system: { tap: { text: "Allow" } } })).toBe("system: { tap: { text: Allow } }");
    expect(writeStep({ read: { as: "total", id: "sum" } })).toBe("read: { id: sum, as: total }");
    expect(writeStep({ window: { height: 2, width: 1 } })).toBe("window: { width: 1, height: 2 }");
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

describe("steps rearranged", () => {
  const T = "name: x\nsteps:\n  # first\n  - a: 1 # beside\n  - b:\n      c: 2\n\n  # third\n  - d: 3\nteardown:\n  - stop:\n";
  const texts = (t: string) => stepsOf(t).map((s) => s.text.split("\n")[0].replace(/ #.*/, ""));

  it("moves a step with its comments, and back to just what it was", () => {
    const moved = moveStep(T, 2, 0);
    expect(texts(moved)).toEqual(["d: 3", "a: 1", "b:"]);
    expect(moved).toContain("# third\n  - d: 3\n  # first\n  - a: 1 # beside");
    expect(moveStep(moved, 0, 2)).toBe(T);
    expect(moved.endsWith("teardown:\n  - stop:\n")).toBe(true);
  });

  it("removes, inserts and writes anew, and leaves the rest alone", () => {
    expect(texts(removeSteps(T, 0, 1))).toEqual(["d: 3"]);
    expect(removeSteps(T, 0, 2)).toBe("name: x\nsteps:\nteardown:\n  - stop:\n");
    expect(texts(insertStep(T, 1, "n: 1\ntimeout: 5s"))).toEqual(["a: 1", "n: 1", "b:", "d: 3"]);
    expect(insertStep(T, 3, "n: 1")).toContain("  - d: 3\n  - n: 1\nteardown:");
    expect(replaceStep(T, 0, "z: 9\non: till")).toBe(T.replace("a: 1 #", "z: 9\n    on: till #"));
    expect(texts(moveStep("steps:\n- a: 1\n- b: 2", 1, 0))).toEqual(["b: 2", "a: 1"]);
    expect(() => removeSteps("name: x\n", 0, 0)).toThrow();
  });

  it("makes a steps file", () => {
    expect(stepsFile("Sign in", ["tap: { id: a }", "on: x\ntap: { id: b }"])).toBe(
      'name: "Sign in"\nsteps:\n  - tap: { id: a }\n  - on: x\n    tap: { id: b }\n',
    );
  });

  it("points a step at another element, its own arguments kept", () => {
    const keys = ["id", "text", "role"];
    expect(withSelector({ setText: { id: "a", to: "x" } }, { text: "B" }, keys)).toEqual({ setText: { text: "B", to: "x" } });
    expect(withSelector({ system: { tap: { id: "a" } } }, { id: "b" }, keys)).toEqual({ system: { tap: { id: "b" } } });
    expect(hasSelector({ wait: "1s" }, keys)).toBe(false);
  });
});

describe("addSecret", () => {
  it("adds it to what there is, however that is written", () => {
    expect(addSecret("name: x\n", "userPassword")).toBe(
      'name: x\nenv: [USER_PASSWORD]\nsecrets: [userPassword]\nvars:\n  userPassword: "${env.USER_PASSWORD}"\n',
    );
    expect(addSecret("env: [A]\nsecrets:\n  - b\nvars: { c: 1 }\n", "pin")).toBe(
      'env: [A, PIN]\nsecrets:\n  - b\n  - pin\nvars: { c: 1, pin: "${env.PIN}" }\n',
    );
    expect(addSecret("vars:\n  c: 1\nenv: []\nsecrets: [pin]\n", "pin")).toBe(
      'vars:\n  pin: "${env.PIN}"\n  c: 1\nenv: [PIN]\nsecrets: [pin]\n',
    );
  });
});

describe("setUnder", () => {
  const flow = `name: Pay # the flow
app: { web: site }

# what the reader does
steps:
  - tap: { id: pay }
`;

  it("puts a new map before the steps, and the comment over them stays theirs", () => {
    expect(setUnder(flow, "guide", "accent", "#4f46e5")).toBe(`name: Pay # the flow
app: { web: site }
guide:
  accent: "#4f46e5"

# what the reader does
steps:
  - tap: { id: pay }
`);
    expect(setUnder("steps:\n  - tap: { id: a }\n", "guide", "fps", 60)).toBe("guide:\n  fps: 60\nsteps:\n  - tap: { id: a }\n");
  });

  it("puts it at the end where there are no steps", () => {
    expect(setUnder("name: x\n", "guide", "theme", "dark")).toBe("name: x\nguide:\n  theme: dark\n");
    expect(setUnder("", "guide", "theme", "dark")).toBe("guide:\n  theme: dark\n");
  });

  it("sets, adds and takes out one key of a block, and leaves the rest", () => {
    const text = `guide:
  title: Paying # its heading
  # the brand's
  accent: "#112233" # blue
  music:
    file: bed.mp3
    volume: 0.2

name: x
`;
    const changed = setUnder(text, "guide", "accent", "#445566");
    expect(changed).toBe(text.replace('"#112233"', '"#445566"'));
    expect(setUnder(text, "guide", "music", { file: "new.mp3", volume: 0.5 })).toBe(
      text.replace("  music:\n    file: bed.mp3\n    volume: 0.2\n", "  music: { file: new.mp3, volume: 0.5 }\n"),
    );
    expect(setUnder(text, "guide", "music", undefined)).toBe(text.replace("  music:\n    file: bed.mp3\n    volume: 0.2\n", ""));
    expect(setUnder(text, "guide", "fps", 60)).toBe(text.replace("volume: 0.2\n", "volume: 0.2\n  fps: 60\n"));
    expect(setUnder(text, "guide", "fps", undefined)).toBe(text);
  });

  it("does the same in a map on one line", () => {
    const text = "guide: { title: Paying, theme: dark } # short\nsteps: []\n";
    expect(setUnder(text, "guide", "theme", "light")).toBe(text.replace("dark", "light"));
    expect(setUnder(text, "guide", "size", "square")).toBe(text.replace("dark }", "dark, size: square }"));
    expect(setUnder(text, "guide", "title", undefined)).toBe(text.replace("title: Paying, ", ""));
    expect(setUnder(text, "guide", "theme", undefined)).toBe(text.replace(", theme: dark", ""));
    expect(setUnder("guide: {}\nname: x\n", "guide", "fps", 60)).toBe("guide: { fps: 60 }\nname: x\n");
    expect(setUnder("guide:\nname: x\n", "guide", "fps", 60)).toBe("guide: { fps: 60 }\nname: x\n");
  });

  it("takes out a map with nothing left in it", () => {
    expect(setUnder("name: x\nguide:\n  theme: dark\nsteps: []\n", "guide", "theme", undefined)).toBe("name: x\nsteps: []\n");
    expect(setUnder("name: x\nguide: { theme: dark }\n", "guide", "theme", undefined)).toBe("name: x\n");
  });

  it("writes how a step is shown, in the step's own lines", () => {
    const step = 'tap: { id: pay }\nsay: Tap **Pay**. # as it is';
    const shown = setUnder(step, "show", "zoom", 2, true);
    expect(shown).toBe(`${step}\nshow: { zoom: 2 }`);
    expect(setUnder(shown, "show", "dim", true, true)).toBe(`${step}\nshow: { zoom: 2, dim: true }`);
    expect(setUnder(shown, "show", "zoom", undefined, true)).toBe(step);
    const text = replaceStep(FLOW, 1, setUnder(stepsOf(FLOW)[1].text, "show", "callout", "Four digits: yes", true));
    expect(text).toContain('    timeout: 20s\n    show: { callout: "Four digits: yes" }\n  - repeat:');
  });

  it("says so where it can't", () => {
    expect(() => setUnder("guide: [a]\n", "guide", "theme", "dark")).toThrow("change it in the YAML");
  });
});
