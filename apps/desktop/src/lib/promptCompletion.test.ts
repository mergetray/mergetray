import { describe, expect, it } from "vitest";
import { completionToken } from "./promptCompletion";

describe("prompt completion", () => {
  it("finds references at the caret without treating URLs or email addresses as triggers", () => {
    expect(completionToken("/rev", 4)).toEqual({ kind: "command", query: "rev", start: 0, end: 4 });
    expect(completionToken("Use $audit", 10)?.kind).toBe("command");
    expect(completionToken("Check @src/main later", 10)).toEqual({
      kind: "file",
      query: "src",
      start: 6,
      end: 10,
    });
    for (const text of ["https://example", "user@example", "Check /tmp"]) {
      expect(completionToken(text, text.length)).toBeNull();
    }
    expect(completionToken("@src", 0, 4)).toBeNull();
  });
});
