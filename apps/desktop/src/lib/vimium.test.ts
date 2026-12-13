import { describe, expect, it } from "vitest";

import { hintLabels } from "./vimium";

describe("hintLabels", () => {
  it("never makes one label a prefix of another", () => {
    for (const count of [1, 2, 13, 14, 15, 27, 100, 200, 500]) {
      const labels = hintLabels(count);
      expect(labels).toHaveLength(count);
      expect(new Set(labels).size).toBe(count);
      for (const label of labels) {
        const longer = labels.filter((other) => other !== label && other.startsWith(label));
        expect(longer).toEqual([]);
      }
    }
  });
});
