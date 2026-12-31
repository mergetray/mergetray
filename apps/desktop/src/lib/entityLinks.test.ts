import { describe, expect, it } from "vitest";

import { entityLink, streamLink } from "./entityLinks";

const id = "01a2c9cc-3961-73b4-b3fe-6a18d0e57608";

describe("entityLink", () => {
  it("reads a stream link", () => {
    expect(entityLink(`mergetray://stream/${id}`)).toEqual({ kind: "stream", id });
    expect(entityLink(`MergeTray://Stream/${id}/`)).toEqual({ kind: "stream", id });
  });

  it("ignores anything that names no stream", () => {
    for (const href of [
      "mergetray://stream/",
      "mergetray://stream",
      `mergetray://stream/${id}/sessions`,
      `mergetray://stream/${id}?tab=code`,
      "mergetray://stream/not an id",
      "mergetray://settings/agents",
      `https://example.test/stream/${id}`,
      `stream/${id}`,
    ])
      expect(entityLink(href), href).toBeNull();
  });

  it("writes the link it reads", () => {
    expect(entityLink(streamLink(id))).toEqual({ kind: "stream", id });
  });
});
