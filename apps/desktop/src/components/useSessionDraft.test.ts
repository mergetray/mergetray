import { describe, expect, it } from "vitest";
import { moveSessionDraft, readSessionDraft, updateSessionDraft } from "./useSessionDraft";

describe("moveSessionDraft", () => {
  it("hands a typed follow-up to another composer, with the agent to send it to", () => {
    updateSessionDraft("session-a", () => ({
      draft: "Run the tests and fix what fails",
      files: ["/tmp/log.txt"],
      choice: { model: "opus", effort: "high" },
    }));
    moveSessionDraft("session-a", "new:stream-1", "claude_code");
    expect(readSessionDraft("new:stream-1")).toEqual({
      agent: "claude_code",
      draft: "Run the tests and fix what fails",
      files: ["/tmp/log.txt"],
      // The new session picks its own model and permissions.
      choice: null,
    });
    expect(readSessionDraft("session-a")).toEqual({ draft: "", files: [], choice: null });
  });

  it("only sets the agent when nothing was typed, keeping what the target had", () => {
    updateSessionDraft("new:stream-2", () => ({ draft: "Earlier idea", files: [], choice: null }));
    moveSessionDraft("session-b", "new:stream-2", "pi");
    expect(readSessionDraft("new:stream-2")).toEqual({
      agent: "pi",
      draft: "Earlier idea",
      files: [],
      choice: null,
    });
  });

  it("drops a choice picked for another agent when nothing was typed", () => {
    updateSessionDraft("new:stream-3", () => ({
      agent: "codex",
      draft: "",
      files: [],
      choice: { model: "gpt", effort: "high", approvalLevel: "codex_auto" },
    }));
    moveSessionDraft("session-c", "new:stream-3", "claude_code");
    expect(readSessionDraft("new:stream-3")).toEqual({
      agent: "claude_code",
      draft: "",
      files: [],
      choice: null,
    });
  });

  it("keeps a choice picked for the same agent when nothing was typed", () => {
    const choice = { model: "opus", effort: "high", approvalLevel: "claude_auto" } as const;
    updateSessionDraft("new:stream-4", () => ({
      agent: "claude_code",
      draft: "",
      files: [],
      choice,
    }));
    moveSessionDraft("session-d", "new:stream-4", "claude_code");
    expect(readSessionDraft("new:stream-4").choice).toEqual(choice);
  });
});
