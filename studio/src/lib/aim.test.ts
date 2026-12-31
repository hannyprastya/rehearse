import { describe, expect, it } from "vitest";
import type { ElementView, ScreenView } from "../api/types";
import { aimOf } from "./aim";

const el = (ref: string, over: Partial<ElementView>): ElementView => ({
  ref,
  depth: 0,
  role: "button",
  states: {},
  rect: { x: 0, y: 0, width: 10, height: 10 },
  selector: {},
  steps: [],
  ...over,
});
const screen: ScreenView = {
  app: "till",
  width: 100,
  height: 100,
  seen: "",
  picture: null,
  elements: [
    el("e1", { id: "pay", label: "Pay" }),
    el("e2", { role: "text", label: "Total\n12.50" }),
    el("e3", { label: "Remove" }),
    el("e4", { label: "Remove" }),
    el("e5", { role: "textField", t: "till.pin", label: "PIN" }),
  ],
};
const KEYS = ["id", "t", "text", "role", "value", "below", "index"];
const at = (step: string) => aimOf(step, screen, KEYS)?.element.ref ?? null;

describe("the element a step is for", () => {
  it("is found by what its selector says", () => {
    expect(at("tap: { id: pay }")).toBe("e1");
    expect(at("tap:\n  id: pay")).toBe("e1");
    expect(at('setText: { t: till.pin, to: "2580" }')).toBe("e5");
    expect(at("see: { text: 'Pay', role: button }")).toBe("e1");
  });

  it("is found by a line of its words", () => {
    expect(at("see: Total")).toBe("e2");
    expect(at('see: "12.50"')).toBe("e2");
  });

  it("is touched by a tap, and only looked at by a check", () => {
    expect(aimOf("tap: { id: pay }", screen, KEYS)?.touches).toBe(true);
    expect(aimOf("see: { id: pay }", screen, KEYS)?.touches).toBe(false);
  });

  it("is none when several match, or none does", () => {
    expect(at("tap: Remove")).toBeNull();
    expect(at("tap: { id: gone }")).toBeNull();
  });

  it("is none when the selector says more than the page can tell", () => {
    expect(at("tap: { text: Remove, index: 1 }")).toBeNull();
    expect(at("tap: { id: pay, below: { text: Total } }")).toBeNull();
    expect(at("see: { text: /Pa.*/ }")).toBeNull();
    expect(at('see: { text: "${total}" }')).toBeNull();
  });

  it("is none for another app's step, or a step about no element", () => {
    expect(at("on: kitchen\ntap: { id: pay }")).toBeNull();
    expect(at("on: till\ntap: { id: pay }")).toBe("e1");
    expect(at("wait: 2s")).toBeNull();
    expect(at("type: Pay")).toBeNull();
    expect(at("notSee: Pay")).toBeNull();
  });
});
