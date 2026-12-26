import { describe, expect, it } from "vitest";

import { LISTEN_SAMPLE_RATE } from "./pcm";
import { type HearingDependencies, TurnStream } from "./turnStream";

/** A full batch of audio (100 ms). */
const BATCH = LISTEN_SAMPLE_RATE / 10;

function settle(): Promise<void> {
  return new Promise((resolve) => {
    setTimeout(resolve, 0);
  });
}

/** A core whose audio calls finish only when the test says so. */
function slowCore(failing = false) {
  const calls: string[] = [];
  const finish: (() => void)[] = [];
  const deps: HearingDependencies = {
    listen: () => Promise.resolve(7),
    hear: () => {
      calls.push("hear");
      return new Promise<void>((resolve, reject) => {
        finish.push(() => {
          if (failing) reject(new Error("closed"));
          else resolve();
        });
      });
    },
    endListening: (_token, commit) => {
      calls.push(commit ? "commit" : "drop");
      return Promise.resolve();
    },
  };
  const next = async () => {
    finish.shift()?.();
    await settle();
  };
  return { calls, deps, next };
}

describe("TurnStream", () => {
  it("sends each batch after the one before, and commits after the last", async () => {
    const core = slowCore();
    const turn = new TurnStream(core.deps, () => undefined);
    await settle();
    turn.push(new Float32Array(BATCH));
    turn.push(new Float32Array(BATCH));
    // The tail, kept so the last word isn't clipped.
    turn.push(new Float32Array(10));
    turn.commit();
    await settle();
    expect(core.calls).toEqual(["hear"]);
    await core.next();
    expect(core.calls).toEqual(["hear", "hear"]);
    await core.next();
    expect(core.calls).toEqual(["hear", "hear", "hear"]);
    await core.next();
    expect(core.calls).toEqual(["hear", "hear", "hear", "commit"]);
  });

  it("still commits when audio fails to go out", async () => {
    const core = slowCore(true);
    const turn = new TurnStream(core.deps, () => undefined);
    await settle();
    turn.push(new Float32Array(BATCH));
    turn.commit();
    await settle();
    expect(core.calls).toEqual(["hear"]);
    await core.next();
    expect(core.calls).toEqual(["hear", "commit"]);
  });

  it("hangs up at once when dropped", async () => {
    const core = slowCore();
    const turn = new TurnStream(core.deps, () => undefined);
    await settle();
    turn.push(new Float32Array(BATCH));
    await settle();
    // A second batch waits behind the first, which hasn't finished.
    turn.push(new Float32Array(BATCH));
    turn.drop();
    await settle();
    expect(core.calls).toEqual(["hear", "drop"]);
    await expect(turn.heard).resolves.toBe("");
    // Audio still waiting when they hung up never goes out.
    await core.next();
    expect(core.calls).toEqual(["hear", "drop"]);
  });
});
