import { describe, expect, it } from "vitest";

import { Pen } from "./pen";

/** How many segments `label` engraves. */
function strokes(label: string) {
  return new Pen().text(label, 0, 0, 1).segments.length / 4;
}

describe("Pen.text", () => {
  it("engraves the comma and ampersand in a module label", () => {
    expect(strokes(",")).toBeGreaterThan(0);
    expect(strokes("&")).toBeGreaterThan(0);
    expect(strokes("Design, Build & Preview")).toBe(
      strokes("Design") + strokes(",") + strokes("Build") + strokes("&") + strokes("Preview"),
    );
  });

  it("leaves a space for a character it has no glyph for", () => {
    expect(strokes("#")).toBe(0);
  });
});
