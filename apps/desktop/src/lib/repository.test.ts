import { expect, test } from "vitest";
import type { RepositoryView } from "../bindings/RepositoryView";
import {
  needsAgentConfigPrompt,
  repositoryFolderName,
  waitingOnRepositoryMove,
} from "./repository";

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

test("holds the first session until a repository move has landed", () => {
  const idle = { pending: false, failed: false, requested: undefined };
  expect(waitingOnRepositoryMove(idle, "a")).toBe(false);
  // While the move runs.
  expect(waitingOnRepositoryMove({ ...idle, pending: true, requested: "b" }, "a")).toBe(true);
  // It succeeded, but the stream detail still shows the old repository.
  expect(waitingOnRepositoryMove({ ...idle, requested: "b" }, "a")).toBe(true);
  // Fresh detail arrived.
  expect(waitingOnRepositoryMove({ ...idle, requested: "b" }, "b")).toBe(false);
  expect(waitingOnRepositoryMove({ ...idle, requested: null }, null)).toBe(false);
  // It failed: the person picks again before starting.
  expect(waitingOnRepositoryMove({ ...idle, failed: true, requested: "b" }, "a")).toBe(true);
});

test("derives repository folder names cleanly from clone paths", () => {
  expect(repositoryFolderName("/Users/dev/code/gitlab-repo")).toBe("gitlab-repo");
  expect(repositoryFolderName("/Users/dev/code/gitlab-repo/")).toBe("gitlab-repo");
  expect(repositoryFolderName("/")).toBe("/");
});
