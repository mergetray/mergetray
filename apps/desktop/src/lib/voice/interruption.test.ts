import { describe, expect, it } from "vitest";

import { counts, decide, type VoiceSituation } from "./interruption";

const idle: VoiceSituation = { working: false, speaking: false, provider: "codex" };
const working: VoiceSituation = { working: true, speaking: true, provider: "codex" };
const talking: VoiceSituation = { working: false, speaking: true, provider: "codex" };

describe("counts", () => {
  it("counts stop, wait, no, and two or more words", () => {
    expect(counts("Stop.")).toBe(true);
    expect(counts("wait")).toBe(true);
    expect(counts("No!")).toBe(true);
    expect(counts("hold on")).toBe(true);
    expect(counts("okay")).toBe(false);
    expect(counts("mm")).toBe(false);
    expect(counts("")).toBe(false);
  });
});

describe("decide", () => {
  it("starts a new turn when he's quiet and done", () => {
    expect(decide("What needs me?", idle)).toEqual({ kind: "follow_up", text: "What needs me?" });
    expect(decide("okay", idle)).toEqual({ kind: "follow_up", text: "okay" });
    expect(decide("  ", idle)).toEqual({ kind: "ignore" });
  });

  it("ignores okay alone while he works or talks", () => {
    expect(decide("okay", working)).toEqual({ kind: "ignore" });
    expect(decide("Okay.", talking)).toEqual({ kind: "ignore" });
  });

  it("ends his turn on stop alone", () => {
    expect(decide("Stop.", working)).toEqual({ kind: "interrupt" });
    expect(decide("stop", talking)).toEqual({ kind: "hush" });
  });

  it("redirects him while he works", () => {
    expect(decide("Look at docs instead", working)).toEqual({
      kind: "steer",
      text: "Look at docs instead",
    });
    expect(decide("wait", working)).toEqual({ kind: "steer", text: "wait" });
  });

  it("queues for Antigravity, which can't be redirected mid-turn", () => {
    expect(decide("Look at docs instead", { ...working, provider: "antigravity" })).toEqual({
      kind: "queue",
      text: "Look at docs instead",
    });
    expect(decide("stop", { ...working, provider: "antigravity" })).toEqual({ kind: "interrupt" });
  });

  it("after his turn, a hold word quiets him and more words start a new turn", () => {
    expect(decide("No", talking)).toEqual({ kind: "hush" });
    expect(decide("And the payments one?", talking)).toEqual({
      kind: "follow_up",
      text: "And the payments one?",
    });
  });
});
