import { describe, expect, it } from "vitest";

import {
  defaultNewStreamRepository,
  isNew,
  isUntouched,
  madeStreams,
  markNew,
  subscribeNew,
  takeNew,
} from "./newStream";
import { stream } from "./streamFixture.test-support";

describe("defaultNewStreamRepository", () => {
  it("uses the sole registered repository before the first stream exists", () => {
    expect(defaultNewStreamRepository([], ["repo-1"])).toBe("repo-1");
    expect(defaultNewStreamRepository([], [])).toBeNull();
    expect(defaultNewStreamRepository([], ["repo-1", "repo-2"])).toBeNull();
  });

  it("prefers the most recently created stream's registered repository", () => {
    const older = stream("older", { repository: "repo-1" });
    const newer = stream("newer", { repository: "repo-2" });
    expect(defaultNewStreamRepository([older, newer], ["repo-1", "repo-2"])).toBe("repo-2");
  });
});

describe("made with New stream", () => {
  it("tells subscribers when a stream is made and when it's left", () => {
    const seen: ReadonlySet<string>[] = [];
    const stop = subscribeNew(() => {
      seen.push(madeStreams());
    });
    markNew("made-then-left");
    expect(isNew("made-then-left")).toBe(true);
    expect(takeNew("made-then-left")).toBe(true);
    expect(isNew("made-then-left")).toBe(false);
    // Leaving one that wasn't new changes nothing.
    expect(takeNew("made-then-left")).toBe(false);
    stop();
    markNew("after-stop");
    expect(seen.map((made) => made.has("made-then-left"))).toEqual([true, false]);
  });
});

describe("isUntouched", () => {
  const empty = (title: string, intent = "", pinnedAt: number | null = null) => ({
    summary: { stream: { title, intent, note: null, pinnedAt } },
    links: [],
    sessions: [],
    terminals: [],
    descendants: [],
    environment: null,
    pullRequest: null,
  });

  it("counts a title as something put in, like context", () => {
    expect(isUntouched(empty("Untitled stream"))).toBe(true);
    expect(isUntouched(empty(""))).toBe(true);
    // A title is enough to archive rather than discard it.
    expect(isUntouched(empty("Hello moto"))).toBe(false);
    expect(isUntouched(empty("Untitled stream", "Imports fail"))).toBe(false);
    expect(isUntouched(empty("Untitled stream", "", 100))).toBe(false);
  });
});
