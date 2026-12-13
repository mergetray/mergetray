import { describe, expect, it } from "vitest";

import { isNew, madeStreams, markNew, subscribeNew, takeNew } from "./newStream";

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
