import { describe, expect, it } from "vitest";
import { commandLine, pairsOf, readChoices, summary, tagsOf } from "./choices";

describe("run choices", () => {
  it("keeps only what is still an option, and drops what is not", () => {
    const kept = JSON.stringify({
      video: true,
      retries: 1,
      screenshots: "failures",
      includeTags: ["smoke", 3, ""],
      seed: "18446744073709551615",
      seedOf: "2026-12-15_10-00-00",
      guide: { format: "pdf" },
      noAi: "yes",
    });
    expect(readChoices(kept)).toEqual({
      video: true,
      retries: 1,
      screenshots: "failures",
      includeTags: ["smoke"],
      seed: "18446744073709551615",
    });
    expect(readChoices("not json")).toEqual({});
    expect(readChoices(null)).toEqual({});
    expect(readChoices(JSON.stringify({ retries: -1, seed: "1e3", screenshots: "some" }))).toEqual({});
  });

  it("says what is chosen in a few words", () => {
    expect(summary({})).toBe("");
    expect(summary({ video: true, retries: 1, includeTags: ["smoke", "login"] })).toBe(
      "video, 1 retry, only smoke, login",
    );
    expect(summary({ retries: 2, noAi: true })).toBe("2 retries, no AI");
  });

  it("gives the command line that does the same", () => {
    expect(commandLine({ video: true, retries: 1 }, { plan: "login" })).toBe(
      "rehearse test --plan login --video --retries 1",
    );
    expect(commandLine({ guide: { format: "pdf", allSteps: true } }, {})).toBe(
      "rehearse guide --format pdf --all-steps",
    );
    expect(commandLine({ guide: { format: "md" } }, {})).toBe("rehearse guide");
    expect(commandLine({ seed: "7" }, { flows: ["flows/login.yaml"] })).toBe("rehearse test --seed 7 flows/login.yaml");
  });

  it("reads tags written either way", () => {
    expect(tagsOf(" smoke, login  slow,,")).toEqual(["smoke", "login", "slow"]);
  });
});

describe("a variable, the platform and devices for one run", () => {
  it("are kept as lines, and a platform only where runs can go", () => {
    const kept = JSON.stringify({
      vars: ["server=http://staging", "no equals", 3],
      platform: "web",
      devices: ["phone=emulator-5554", "=x"],
    });
    expect(readChoices(kept)).toEqual({ vars: ["server=http://staging"], platform: "web", devices: ["phone=emulator-5554"] });
    expect(readChoices(JSON.stringify({ platform: "mars" }))).toEqual({});
  });

  it("are read from what is typed, a wrong line said", () => {
    expect(pairsOf(" server=http://x \n\nuser=ann\n")).toEqual({ pairs: ["server=http://x", "user=ann"], wrong: null });
    expect(pairsOf("server").wrong).toBe("`server` is not name=value");
  });

  it("show in the summary and in the command line", () => {
    const c = { vars: ["server=http://x"], platform: "android", devices: ["phone=emulator-5554"] };
    expect(summary(c)).toBe("variable server, on android, phone=emulator-5554");
    expect(commandLine(c, { plan: "smoke" })).toBe(
      "rehearse test --plan smoke --var server=http://x --platform android --device phone=emulator-5554",
    );
  });
});
