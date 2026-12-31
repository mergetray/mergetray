import { describe, expect, it } from "vitest";

import { previewSetupProposal } from "./previewSetupProposal";

describe("previewSetupProposal", () => {
  it("reads proposed servers and the ones they replace", () => {
    expect(
      previewSetupProposal({
        repository: "acme/web",
        servers: [
          { name: "Web app", command: "pnpm dev", teardownCommand: "" },
          { name: "iOS", command: "xcodebuild", teardownCommand: "xcrun simctl delete x" },
        ],
        previousServers: [{ name: "Preview", command: "npm start", teardownCommand: "" }],
      }),
    ).toEqual({
      kind: "servers",
      repository: "acme/web",
      servers: [
        { name: "Web app", command: "pnpm dev", teardownCommand: "" },
        { name: "iOS", command: "xcodebuild", teardownCommand: "xcrun simctl delete x" },
      ],
      previousServers: [{ name: "Preview", command: "npm start", teardownCommand: "" }],
    });
  });

  it("reads a proposal to mark the preview unavailable", () => {
    expect(
      previewSetupProposal({ repository: "acme/cli", unavailableReason: "It's a CLI." }),
    ).toEqual({ kind: "unavailable", repository: "acme/cli", reason: "It's a CLI." });
  });

  it("ignores other configuration changes", () => {
    expect(previewSetupProposal(null)).toBeNull();
    expect(previewSetupProposal({ change: { name: "Nightly" } })).toBeNull();
    expect(previewSetupProposal({ repository: "acme/web", servers: [{ name: 1 }] })).toBeNull();
  });
});
