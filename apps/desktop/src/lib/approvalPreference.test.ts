import { expect, it } from "vitest";

import { defaultApproval } from "./approvalPreference";

it("defaults Antigravity sessions to auto mode alongside Claude Code and Codex", () => {
  expect(defaultApproval).toEqual({
    claude_code: "claude_auto",
    codex: "codex_auto",
    pi: "pi_ask_outside",
    antigravity: "antigravity_auto",
  });
});
