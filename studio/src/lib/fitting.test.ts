import { describe, expect, it } from "vitest";
import type { FittingStep, Step } from "../api/types";
import { WORDS, askedFirst, asks, chooserAfter, isGiven } from "./fitting";

const file: FittingStep = { step: { chooseFile: { id: "upload", file: "" } }, needs: "file" };
const tap: FittingStep = { step: { tap: { id: "upload" } } };

describe("the steps that fit an element", () => {
  it("asks a file field for a file before it is tapped, and a field for its text", () => {
    expect(askedFirst([file, tap])).toBe(file);
    const text: FittingStep = { step: { system: { setText: { id: "a", to: "" } } }, needs: "to" };
    expect(askedFirst([tap, text])).toBe(text);
    expect(askedFirst([tap])).toBeNull();
  });

  it("asks for a file in words of its own", () => {
    expect(WORDS.chooseFile).toBe("Choose a file");
    expect(asks("file", "Upload")).toContain("fixtures/import.xlsx");
    expect(asks("to", "PIN")).toBe("PIN");
    expect(asks("to")).toBe("The text to type");
  });

  it("has a chooser open from the tap that opened it to the step that closes it", () => {
    const see: Step = { see: { id: "upload" } };
    const give: Step = { chooseFile: { id: "upload", file: "a.csv" } };
    expect(chooserAfter(null, tap.step, { status: "passed", instead: file })).toBe(file);
    expect(chooserAfter(null, tap.step, { status: "passed" })).toBeNull();
    expect(chooserAfter(file, give, { status: "passed" })).toBeNull();
    expect(chooserAfter(file, give, { status: "failed" }), "no such file: another can be named").toBe(file);
    expect(chooserAfter(file, see, { status: "failed" })).toBeNull();
    expect(chooserAfter(file, see, null), "refused before it was taken").toBe(file);
  });

  it("takes an empty text, and no empty file or variable", () => {
    expect([isGiven("to", ""), isGiven("file", " "), isGiven("as", "")]).toEqual([true, false, false]);
    expect([isGiven("file", "a b.csv"), isGiven("as", "total"), isGiven("as", "1x")]).toEqual([true, true, false]);
  });
});
