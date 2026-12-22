import { describe, expect, it } from "vitest";

import { issueUnavailable, STREAM_KIND_OPTIONS } from "./streamKind";

const delivery = {
  kind: "delivery",
  hasPullRequest: false,
  commits: 0,
  uncommitted: 0,
  building: false,
  inspection: "ready",
} as const;

describe("issueUnavailable", () => {
  it("allows Issue for a stream with no work to ship", () => {
    expect(issueUnavailable({ ...delivery, commits: null, uncommitted: null })).toBe(null);
    expect(issueUnavailable(delivery)).toBe(null);
  });

  it("refuses Issue once a Delivery stream has a pull request", () => {
    expect(issueUnavailable({ ...delivery, hasPullRequest: true })).toBe("Has a pull request");
  });

  it("refuses Issue once a Delivery stream has commits ahead of its base", () => {
    expect(issueUnavailable({ ...delivery, commits: 1 })).toBe("Has 1 commit");
    expect(issueUnavailable({ ...delivery, commits: 3 })).toBe("Has 3 commits");
  });

  it("refuses Issue while a Delivery stream has uncommitted changes", () => {
    expect(issueUnavailable({ ...delivery, uncommitted: 2 })).toBe("Has uncommitted changes");
  });

  it("refuses Issue while a Delivery stream is building", () => {
    expect(issueUnavailable({ ...delivery, building: true })).toBe("Building right now");
  });

  it("waits for the worktree to be checked before allowing Issue", () => {
    const unknown = { ...delivery, commits: null, uncommitted: null };
    expect(issueUnavailable({ ...unknown, inspection: "pending" })).toBe("Checking for changes…");
    expect(issueUnavailable({ ...unknown, inspection: "failed" })).toBe(
      "Couldn't check for changes",
    );
    // What's already known explains it better.
    expect(issueUnavailable({ ...unknown, inspection: "pending", hasPullRequest: true })).toBe(
      "Has a pull request",
    );
    expect(issueUnavailable({ ...unknown, inspection: "pending", building: true })).toBe(
      "Building right now",
    );
  });

  it("never disables Issue on a stream that is already one", () => {
    expect(
      issueUnavailable({
        kind: "issue",
        hasPullRequest: true,
        commits: 2,
        uncommitted: 1,
        building: true,
        inspection: "pending",
      }),
    ).toBe(null);
  });
});

describe("STREAM_KIND_OPTIONS", () => {
  it("lists Issue first, then Delivery, each with a line of sub text", () => {
    expect(
      STREAM_KIND_OPTIONS.map(({ value, label, description }) => [value, label, description]),
    ).toEqual([
      ["issue", "Issue", "Document an issue or write a plan"],
      ["delivery", "Delivery", "Build and ship a change"],
    ]);
  });
});
