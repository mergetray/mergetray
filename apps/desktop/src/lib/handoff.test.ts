import { expect, it } from "vitest";

import type { Repository } from "../bindings/Repository";
import { matchHandoffRepository } from "./handoff";

it("matches the closest repository to a handoff without matching sibling folders", () => {
  const repository = (clonePath: string): Repository => ({
    id: clonePath,
    clonePath,
    repo: null,
    defaultBranch: "main",
    createdAt: 0,
    launchCommand: "",
    checksCommand: "",
    previewCommand: "",
    previewTeardownCommand: "",
    previewUrl: "",
    previewUnavailable: "",
    agentConfigTrusted: null,
    excludedFiles: [],
    mergeMethod: null,
  });
  const parent = repository("/work");
  const nested = repository("/work/app/");
  const repositories = [parent, nested];
  expect(matchHandoffRepository("/work/app/src", repositories)).toBe(nested);
  expect(matchHandoffRepository("/work/app", [...repositories].reverse())).toBe(nested);
  expect(matchHandoffRepository("/work/application", repositories)).toBe(parent);
  expect(matchHandoffRepository("/elsewhere", repositories)).toBeUndefined();
  expect(matchHandoffRepository(null, repositories)).toBeUndefined();
});
