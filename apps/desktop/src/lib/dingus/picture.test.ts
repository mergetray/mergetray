import { describe, expect, it } from "vitest";

import { isBlank, toBase64 } from "./picture";

describe("isBlank", () => {
  const pixels = (count: number, alpha: (index: number) => number) => {
    const data = new Uint8ClampedArray(count * 4);
    for (let i = 0; i < count; i += 1) data[i * 4 + 3] = alpha(i);
    return data;
  };

  it("calls a picture blank when almost nothing shows", () => {
    expect(isBlank(pixels(10_000, () => 0))).toBe(true);
    expect(isBlank(pixels(10_000, () => 4))).toBe(true);
    // A few stray pixels aren't a character.
    expect(isBlank(pixels(10_000, (i) => (i < 5 ? 255 : 0)))).toBe(true);
  });

  it("calls a picture drawn when a character shows", () => {
    expect(isBlank(pixels(10_000, (i) => (i < 500 ? 255 : 0)))).toBe(false);
  });
});

describe("toBase64", () => {
  it("encodes bytes as btoa would", () => {
    const bytes = new TextEncoder().encode("Dingus!");
    expect(toBase64(bytes)).toBe(btoa("Dingus!"));
  });

  it("copes with more bytes than fit in one call", () => {
    const bytes = new Uint8Array(200_000).map((_, i) => i % 251);
    const expected = btoa(Array.from(bytes, (byte) => String.fromCharCode(byte)).join(""));
    expect(toBase64(bytes)).toBe(expected);
  });
});
