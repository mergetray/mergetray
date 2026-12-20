import { describe, expect, it } from "vitest";

import type { ActorKind } from "../bindings/ActorKind";
import type { Stream } from "../bindings/Stream";
import { archivedElsewhere } from "./archivedElsewhere";
import { stream } from "./streamFixture.test-support";

const open = (): Stream => stream("s").stream;
const archived = (closedBy: ActorKind | null): Stream => ({
  ...stream("s", { attention: "done" }).stream,
  closure: { reason: "resolved", closedAt: 1, closedBy },
});

describe("archivedElsewhere", () => {
  it("is true when automation archives the open stream", () => {
    expect(archivedElsewhere(open(), archived("automation"))).toBe(true);
  });

  it("is true when an agent or sync archives it", () => {
    expect(archivedElsewhere(open(), archived("agent"))).toBe(true);
    expect(archivedElsewhere(open(), archived("sync"))).toBe(true);
  });

  it("is false when the person archived it", () => {
    expect(archivedElsewhere(open(), archived("human"))).toBe(false);
  });

  it("is false for the optimistic render of the person's own archive", () => {
    // `optimisticSummary` marks the stream done but leaves its closure null.
    const optimistic: Stream = { ...open(), attention: "done", closure: null };
    expect(archivedElsewhere(open(), optimistic)).toBe(false);
    // The server's copy then arrives against an already-done stream.
    expect(archivedElsewhere(optimistic, archived("human"))).toBe(false);
  });

  it("is false for a stream that was already archived", () => {
    expect(archivedElsewhere(archived("automation"), archived("automation"))).toBe(false);
  });

  it("is false before the stream was seen or once it's gone", () => {
    expect(archivedElsewhere(null, archived("automation"))).toBe(false);
    expect(archivedElsewhere(open(), null)).toBe(false);
  });

  it("is false when the stream changes", () => {
    const other: Stream = { ...archived("automation"), id: "other" };
    expect(archivedElsewhere(open(), other)).toBe(false);
  });

  it("is false while the stream stays open", () => {
    expect(archivedElsewhere(open(), open())).toBe(false);
  });
});
