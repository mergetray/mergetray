import { describe, expect, it } from "vitest";

import { commentChipLabel } from "./commentChip";

describe("commentChipLabel", () => {
  it("counts open comments when none are resolved", () => {
    expect(commentChipLabel([{ status: "open" }])).toBe("1 open comment");
    expect(commentChipLabel([{ status: "open" }, { status: "open" }])).toBe("2 open comments");
  });

  it("counts resolved comments when none are open", () => {
    expect(commentChipLabel([{ status: "resolved" }])).toBe("1 resolved comment");
    expect(commentChipLabel([{ status: "resolved" }, { status: "resolved" }])).toBe(
      "2 resolved comments",
    );
  });

  it("treats won't fix as resolved", () => {
    expect(commentChipLabel([{ status: "wont_fix" }, { status: "resolved" }])).toBe(
      "2 resolved comments",
    );
  });

  it("shows both counts when mixed", () => {
    expect(commentChipLabel([{ status: "resolved" }, { status: "open" }])).toBe(
      "1 resolved · 1 open comment",
    );
    expect(
      commentChipLabel([
        { status: "resolved" },
        { status: "wont_fix" },
        { status: "open" },
        { status: "open" },
        { status: "open" },
      ]),
    ).toBe("2 resolved · 3 open comments");
  });
});
