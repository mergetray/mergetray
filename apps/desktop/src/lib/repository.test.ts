import { expect, test } from "vitest";
import type { RepositoryView } from "../bindings/RepositoryView";
import { needsAgentConfigPrompt } from "./repository";

function repositoryView(
  agentConfigTrusted: boolean | null,
  codexConfigTrusted = false,
): RepositoryView {
  return {
    health: "ok",
    codexConfigTrusted,
    repository: {
      id: "repo-1",
      repo: { owner: "acme", name: "widgets" },
      clonePath: "/tmp/widgets",
      defaultBranch: "main",
      createdAt: 0,
      launchCommand: "",
      checksCommand: "",
      excludedFiles: [],
      mergeMethod: null,
      previewCommand: "",
      previewTeardownCommand: "",
      previewUrl: "",
      previewUnavailable: "",
      agentConfigTrusted,
    },
  };
}

test("prompts on first Codex launch unless Codex user config already trusts the repository", () => {
  expect(needsAgentConfigPrompt(repositoryView(null, false), "codex")).toBe(true);
  expect(needsAgentConfigPrompt(repositoryView(null, true), "codex")).toBe(false);
  expect(needsAgentConfigPrompt(repositoryView(true, false), "codex")).toBe(false);
  expect(needsAgentConfigPrompt(repositoryView(false, true), "codex")).toBe(false);
});

test("keeps Claude Code, Pi, and Antigravity trust prompting rules unchanged", () => {
  expect(needsAgentConfigPrompt(repositoryView(null, true), "claude_code")).toBe(true);
  expect(needsAgentConfigPrompt(repositoryView(null, true), "pi")).toBe(true);
  expect(needsAgentConfigPrompt(repositoryView(false, true), "claude_code")).toBe(false);
  expect(needsAgentConfigPrompt(repositoryView(false, true), "pi")).toBe(false);
  expect(needsAgentConfigPrompt(repositoryView(null, true), "antigravity")).toBe(true);
  expect(needsAgentConfigPrompt(repositoryView(false, true), "antigravity")).toBe(true);
  expect(needsAgentConfigPrompt(repositoryView(true, false), "antigravity")).toBe(false);
  expect(needsAgentConfigPrompt(null, "codex")).toBe(false);
  expect(needsAgentConfigPrompt(undefined, "codex")).toBe(false);
});
