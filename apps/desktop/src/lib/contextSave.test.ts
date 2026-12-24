import { expect, it } from "vitest";

import { saveDelay } from "./contextSave";

it("saves at once when the doc gains or loses all its text, and waits otherwise", () => {
  // Context appearing or disappearing changes what the stream offers next.
  expect(saveDelay("", "Imports fail")).toBe(0);
  expect(saveDelay("Imports fail", "")).toBe(0);
  // Ordinary typing batches into one save after a pause.
  expect(saveDelay("Imports fail", "Imports fail on large files")).toBe(3000);
  expect(saveDelay("", "")).toBe(3000);
});
