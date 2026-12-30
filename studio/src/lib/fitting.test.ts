import { describe, expect, it } from "vitest";
import type { FittingStep } from "../api/types";
import { WORDS, askedFirst, asks, isGiven } from "./fitting";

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

  it("takes an empty text, and no empty file or variable", () => {
    expect([isGiven("to", ""), isGiven("file", " "), isGiven("as", "")]).toEqual([true, false, false]);
    expect([isGiven("file", "a b.csv"), isGiven("as", "total"), isGiven("as", "1x")]).toEqual([true, true, false]);
  });
});
