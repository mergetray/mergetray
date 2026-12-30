import { describe, expect, it } from "vitest";

import { assistantNameOf, DEFAULT_ASSISTANT_NAME, MAX_ASSISTANT_NAME_CHARS } from "./assistantName";

describe("assistantNameOf", () => {
  it("is Dingus while he wears the wizard", () => {
    expect(assistantNameOf(null)).toBe("Dingus");
    expect(DEFAULT_ASSISTANT_NAME).toBe("Dingus");
  });

  it("is the skin's name when one is in use", () => {
    expect(assistantNameOf({ name: "Hippy" })).toBe("Hippy");
    expect(assistantNameOf({ name: "  Hippy \n" })).toBe("Hippy");
  });

  it("is never empty, and stays short and on one line", () => {
    expect(assistantNameOf({ name: "   " })).toBe("Dingus");
    expect(assistantNameOf({ name: "Clippy\nthe second" })).toBe("Clippy the second");
    const long = assistantNameOf({ name: "A very long name for a paperclip friend" });
    expect(Array.from(long).length).toBeLessThanOrEqual(MAX_ASSISTANT_NAME_CHARS);
    expect(long.endsWith("…")).toBe(true);
  });
});
