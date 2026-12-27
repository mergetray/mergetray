import { describe, expect, it } from "vitest";

import { decodePcm, encodePcm, joinSamples } from "./pcm";

describe("pcm", () => {
  it("round-trips samples through 16-bit base64", () => {
    const samples = new Float32Array([0, 0.5, -0.5, 1, -1]);
    const decoded = decodePcm(encodePcm(samples));
    expect(decoded).toHaveLength(5);
    decoded.forEach((value, i) => {
      expect(value).toBeCloseTo(samples[i] ?? 0, 3);
    });
  });

  it("writes little-endian bytes and clamps", () => {
    const bytes = atob(encodePcm(new Float32Array([2, -2])));
    expect(Array.from({ length: bytes.length }, (_, index) => bytes.charCodeAt(index))).toEqual([
      0xff, 0x7f, 0x01, 0x80,
    ]);
  });

  it("ignores a trailing odd byte", () => {
    expect(decodePcm(btoa("\u0000@\u0001"))).toHaveLength(1);
  });

  it("joins chunks in order", () => {
    expect([...joinSamples([new Float32Array([1, 2]), new Float32Array([3])])]).toEqual([1, 2, 3]);
  });
});
