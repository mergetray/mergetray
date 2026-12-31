import { describe, expect, it, vi } from "vitest";

import { fixRequest, makeSkin, MAX_CHANGE_CHARS } from "./maker";

describe("fixRequest", () => {
  it("lists what testing found", () => {
    expect(fixRequest(["Calling: glow is not defined", "At rest: It drew nothing."])).toBe(
      "Fix these problems found while testing it:\n- Calling: glow is not defined\n- At rest: It drew nothing.",
    );
  });

  it("stays within what the core takes as a change, however long the errors", () => {
    const request = fixRequest([
      "Calling: " + "x".repeat(50_000),
      "Clicked: " + "y".repeat(50_000),
    ]);
    expect(Array.from(request).length).toBeLessThanOrEqual(MAX_CHANGE_CHARS);
    expect(request).toContain("Calling: ");
    expect(request).toContain("Clicked: ");
  });
});

describe("makeSkin", () => {
  interface Draft {
    source: string;
    problems: string[];
    leftOut: string[];
  }
  interface Check {
    problems: string[];
    picture: string | null;
  }
  const good: Draft = { source: "export default function good() {}", problems: [], leftOut: [] };
  const bad: Draft = { source: "export default function bad() {}", problems: [], leftOut: [] };
  const passes: Check = { problems: [], picture: "data:image/png;base64,AAAA" };

  it("writes and tries out a skin, without retrying one that works", async () => {
    const generate = vi.fn(() => Promise.resolve(good));
    const check = vi.fn(() => Promise.resolve(passes));
    const made = await makeSkin(
      { description: "An orb", previous: null, feedback: null },
      { generate, check },
    );
    expect(made).toEqual({ ...good, ...passes, retried: false });
    expect(generate).toHaveBeenCalledTimes(1);
    expect(check).toHaveBeenCalledWith(good.source);
  });

  it("feeds what testing found back once, and shows the fixed version", async () => {
    const generate = vi
      .fn<
        (request: {
          description: string;
          previous: string | null;
          feedback: string | null;
        }) => Promise<Draft>
      >()
      .mockResolvedValueOnce(bad)
      .mockResolvedValueOnce({ ...good, leftOut: ["Cursor tracking: no pointer input."] });
    const check = vi
      .fn<(source: string) => Promise<Check>>()
      .mockResolvedValueOnce({ problems: ["Calling: glow is not defined"], picture: null })
      .mockResolvedValueOnce(passes);
    const stages: string[] = [];
    const made = await makeSkin(
      { description: "An orb", previous: null, feedback: null },
      { generate, check, onStage: (stage) => stages.push(stage) },
    );
    expect(generate.mock.calls[1]?.[0]).toEqual({
      description: "An orb",
      previous: bad.source,
      feedback: fixRequest(["Calling: glow is not defined"]),
    });
    expect(made).toMatchObject({ source: good.source, problems: [], retried: true });
    expect(made.leftOut).toEqual(["Cursor tracking: no pointer input."]);
    expect(stages).toEqual(["writing", "checking", "fixing", "checking"]);
  });

  it("retries on problems the core found without starting the skin", async () => {
    const generate = vi
      .fn()
      .mockResolvedValueOnce({ ...bad, problems: ["The module calls `require`."] })
      .mockResolvedValueOnce(good);
    const check = vi.fn(() => Promise.resolve(passes));
    const made = await makeSkin(
      { description: "An orb", previous: null, feedback: null },
      { generate, check },
    );
    expect(check).toHaveBeenCalledTimes(1);
    expect(check).toHaveBeenCalledWith(good.source);
    expect(made.retried).toBe(true);
  });

  it("retries only once, then shows what's still wrong", async () => {
    const generate = vi.fn(() => Promise.resolve(bad));
    const check = vi.fn(() =>
      Promise.resolve({ problems: ["Calling: still broken"], picture: null }),
    );
    const made = await makeSkin(
      { description: "An orb", previous: null, feedback: null },
      { generate, check },
    );
    expect(generate).toHaveBeenCalledTimes(2);
    expect(made).toMatchObject({
      problems: ["Calling: still broken"],
      picture: null,
      retried: true,
    });
  });

  it("keeps the first problems when the retry itself can't be written", async () => {
    const generate = vi
      .fn()
      .mockResolvedValueOnce(bad)
      .mockRejectedValueOnce(new Error("Codex didn't finish the skin in time."));
    const check = vi.fn(() =>
      Promise.resolve({ problems: ["Calling: glow is not defined"], picture: null }),
    );
    const made = await makeSkin(
      { description: "An orb", previous: null, feedback: null },
      { generate, check },
    );
    expect(made).toMatchObject({
      source: bad.source,
      problems: [
        "Calling: glow is not defined",
        "Fixing it automatically didn't work: Codex didn't finish the skin in time.",
      ],
      retried: true,
    });
  });
});
