// Node, not a DOM: lockDown changes the global for good, so it gets a file of its own.
import { describe, expect, it } from "vitest";

import { lockDown } from "./lockdown";

describe("lockDown", () => {
  it("removes loading globals and puts the timed frames in place of the worker's own", () => {
    const requestAnimationFrame = () => 1;
    const cancelAnimationFrame = () => undefined;
    lockDown({ requestAnimationFrame, cancelAnimationFrame });
    expect(Reflect.get(globalThis, "fetch")).toBeUndefined();
    expect(Reflect.get(globalThis, "requestAnimationFrame")).toBe(requestAnimationFrame);
    expect(Reflect.get(globalThis, "cancelAnimationFrame")).toBe(cancelAnimationFrame);
    // And a skin can't put them back.
    expect(Reflect.set(globalThis, "requestAnimationFrame", () => 2)).toBe(false);
    expect(Reflect.get(globalThis, "requestAnimationFrame")).toBe(requestAnimationFrame);
  });
});
