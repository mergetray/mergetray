import { describe, expect, it } from "vitest";

import { findSpans } from "./streamFind";

describe("findSpans", () => {
  it("maps matches to the segments they start and end in", () => {
    // Segments: "Hello " [0,6), "wor" [6,9), "ld hello" [9,17)
    const segments = [
      { start: 0, end: 6 },
      { start: 6, end: 9 },
      { start: 9, end: 17 },
    ];
    expect(findSpans("Hello world hello", segments, "hello")).toEqual([
      { start: 0, startOffset: 0, end: 0, endOffset: 5 },
      { start: 2, startOffset: 3, end: 2, endOffset: 8 },
    ]);
    expect(findSpans("Hello world hello", segments, "o wor")).toEqual([
      { start: 0, startOffset: 4, end: 1, endOffset: 3 },
    ]);
  });

  it("stays fast with many matches across many segments", () => {
    const count = 20_000;
    const text = "ab ".repeat(count);
    const segments = Array.from({ length: count }, (_, index) => ({
      start: index * 3,
      end: index * 3 + 3,
    }));
    const began = performance.now();
    const spans = findSpans(text, segments, "ab");
    expect(spans).toHaveLength(count);
    expect(spans.at(-1)).toEqual({
      start: count - 1,
      startOffset: 0,
      end: count - 1,
      endOffset: 2,
    });
    expect(performance.now() - began).toBeLessThan(200);
  });
});
