import { describe, expect, it } from "vitest";

import { findQuote, quoteInDoc } from "./contextComments";

const DOC =
  "Intro\n\n## Approach\n\nRefresh **everything**, every\ntime.\n\n### Detail\n\nMore\n\n## Acceptance\n\n- [x](https://a.b) done";

describe("quoteInDoc", () => {
  it("finds a quote as the doc shows it, in its section", () => {
    expect(quoteInDoc(DOC, "Approach", "everything, every time")).toBe(true);
    expect(quoteInDoc(DOC, "approach", "More")).toBe(true);
    expect(quoteInDoc(DOC, "Acceptance", "x done")).toBe(true);
    expect(quoteInDoc(DOC, "Acceptance", "Acceptance")).toBe(true);
  });
});

describe("findQuote", () => {
  it("matches across any run of whitespace", () => {
    expect(findQuote("Refresh everything,\n every  time.", "everything, every time")).toEqual([
      8, 32,
    ]);
  });
});
