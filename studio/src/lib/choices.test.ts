import { describe, expect, it } from "vitest";
import { commandLine, readChoices, summary, tagsOf } from "./choices";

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
