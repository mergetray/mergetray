import { expect, it } from "vitest";

import { sessionFailureHelp } from "./sessionFailure";

it.each([
  "Not logged in · Please run /login",
  "Failed to authenticate. API Error: 401 OAuth access token is invalid.",
])("says how to sign in to Claude Code outside MergeTray: %s", (error) => {
  const help = sessionFailureHelp("claude_code", error);
  expect(help?.title).toBe("Claude Code isn’t signed in");
  expect(help?.explanation).toContain("/login doesn’t work in MergeTray");
  expect(help?.recovery).toContain("claude auth login");
});

it.each([
  "OAuth session expired and could not be refreshed",
  "Failed to authenticate. OAuth session expired and could not be refreshed.",
])("keeps the expired-login guidance: %s", (error) => {
  const help = sessionFailureHelp("claude_code", error);
  expect(help?.title).toBe("Claude Code needs you to sign in again");
});

it("adds nothing to errors that aren’t about signing in, or from other agents", () => {
  expect(sessionFailureHelp("claude_code", "API Error: 529 Overloaded")).toBeUndefined();
  expect(sessionFailureHelp("codex", "Not logged in · Please run /login")).toBeUndefined();
});
