import { expect, it } from "vitest";

import { formatTimeZone } from "./schedule";

it("formats IANA time zones into compact human-readable labels", () => {
  const winter = new Date("2026-01-15T12:00:00Z");
  const la = formatTimeZone("America/Los_Angeles", winter);
  expect(la).not.toContain("America/");
  expect(la).not.toContain("_");
  expect(la).toMatch(/PST|PT|GMT-8/);

  expect(formatTimeZone("UTC", winter)).toBe("UTC");
});

it("falls back cleanly for unrecognized time zone names", () => {
  expect(formatTimeZone("Mars/Olympus_Mons")).toBe("Olympus Mons");
});
