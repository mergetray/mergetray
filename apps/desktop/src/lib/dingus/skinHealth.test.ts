import { afterEach, describe, expect, it, vi } from "vitest";

import {
  clearSkinFailures,
  reportSkinFailure,
  skinFailure,
  skinKey,
  subscribeToSkinFailures,
} from "./skinHealth";

describe("skin health", () => {
  afterEach(clearSkinFailures);

  const orb = { id: "orb", updatedAt: 1 };

  it("remembers why a skin failed, and tells listeners", () => {
    const listener = vi.fn();
    const unsubscribe = subscribeToSkinFailures(listener);
    reportSkinFailure(skinKey(orb), "Calling: glow is not defined");
    expect(skinFailure(skinKey(orb))).toBe("Calling: glow is not defined");
    expect(listener).toHaveBeenCalledTimes(1);
    unsubscribe();
    reportSkinFailure(skinKey(orb), "again");
    expect(listener).toHaveBeenCalledTimes(1);
  });

  it("forgets a failure once the skin is saved again", () => {
    reportSkinFailure(skinKey(orb), "Calling: glow is not defined");
    expect(skinFailure(skinKey({ ...orb, updatedAt: 2 }))).toBeNull();
  });
});
