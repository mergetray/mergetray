import { describe, expect, it } from "vitest";
import type { RepositoryView } from "../bindings/RepositoryView";
import {
  buildRepositoryChoices,
  eligibleMachinesForRepository,
  findRepositoryKeyById,
  resolveRepositoryOnDevice,
  resolveTargetDevice,
  type MachineRepositories,
} from "./newStreamTarget";

function repoView(
  id: string,
  owner: string | null,
  name: string | null,
  clonePath: string,
): RepositoryView {
  return {
    repository: {
      id,
      repo: owner !== null && name !== null ? { owner, name } : null,
      clonePath,
      defaultBranch: "main",
      createdAt: 0,
      launchCommand: "",
      checksCommand: "",
      excludedFiles: [],
      mergeMethod: null,
      previewUnavailable: "",
      agentConfigTrusted: true,
      postAgentReviewsToGithub: false,
    },
    health: "ok",
    codexConfigTrusted: true,
    servers: [],
  };
}

const localMergetray = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
const studioMergetray = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");
const localOnly = repoView("repo-local-only", "acme", "local-only", "/Users/a/local-only");
const studioOnly = repoView("repo-studio-only", "acme", "studio-only", "/Users/b/studio-only");
const localNotes = repoView("repo-local-notes", null, null, "/Users/a/notes");
const studioNotes = repoView("repo-studio-notes", null, null, "/Users/b/notes");

const machines: MachineRepositories[] = [
  { deviceId: undefined, name: "This Mac", repositories: [localMergetray, localOnly, localNotes] },
  {
    deviceId: "dev-studio",
    name: "Mac Studio",
    repositories: [studioMergetray, studioOnly, studioNotes],
  },
  { deviceId: "dev-mini", name: "Mac mini", repositories: [] },
];

describe("newStreamTarget", () => {
  it("weaves GitHub repositories across machines and disambiguates same-named local clones", () => {
    const choices = buildRepositoryChoices(machines, null);
    const mt = choices.find((c) => c.key === "github:mergetray/mergetray");
    expect(mt?.label).toBe("mergetray/mergetray");
    expect(mt?.registrations.map((r) => r.deviceId)).toEqual([undefined, "dev-studio"]);

    const notesChoices = choices.filter((c) => c.label.startsWith("notes"));
    expect(notesChoices.map((c) => c.label)).toEqual(["notes (This Mac)", "notes (Mac Studio)"]);
  });

  it("filters eligible machines to those that have the selected repository", () => {
    const choices = buildRepositoryChoices(machines, null);
    const mtKey = findRepositoryKeyById(choices, "repo-local-mt");
    expect(mtKey).toBe("github:mergetray/mergetray");

    expect(
      eligibleMachinesForRepository(machines, choices, mtKey, null).map((m) => m.name),
    ).toEqual(["This Mac", "Mac Studio"]);

    const studioOnlyKey = findRepositoryKeyById(choices, "repo-studio-only");
    expect(
      eligibleMachinesForRepository(machines, choices, studioOnlyKey, null).map((m) => m.name),
    ).toEqual(["Mac Studio"]);

    // No repository selected allows any connected machine.
    expect(eligibleMachinesForRepository(machines, choices, null, null).map((m) => m.name)).toEqual(
      ["This Mac", "Mac Studio", "Mac mini"],
    );
  });

  it("defaults to This Mac when eligible, respects explicit choice, and falls back for remote-only repos", () => {
    const choices = buildRepositoryChoices(machines, null);
    const mtEligible = eligibleMachinesForRepository(
      machines,
      choices,
      "github:mergetray/mergetray",
      null,
    );
    expect(resolveTargetDevice(undefined, mtEligible)).toBeUndefined();
    expect(resolveTargetDevice("dev-studio", mtEligible)).toBe("dev-studio");
    expect(resolveTargetDevice("dev-mini", mtEligible)).toBeUndefined();

    const studioOnlyEligible = eligibleMachinesForRepository(
      machines,
      choices,
      "github:acme/studio-only",
      null,
    );
    expect(resolveTargetDevice(undefined, studioOnlyEligible)).toBe("dev-studio");
  });

  it("resolves the target machine's own RepositoryView for a woven repository", () => {
    const choices = buildRepositoryChoices(machines, null);
    expect(
      resolveRepositoryOnDevice(choices, "github:mergetray/mergetray", undefined)?.repository.id,
    ).toBe("repo-local-mt");
    expect(
      resolveRepositoryOnDevice(choices, "github:mergetray/mergetray", "dev-studio")?.repository.id,
    ).toBe("repo-studio-mt");
  });

  it("locks sub-streams to their parent's machine and its repositories", () => {
    const locked = { deviceId: "dev-studio" as const, name: "Mac Studio" };
    const choices = buildRepositoryChoices(machines, locked);
    expect(choices.map((c) => c.key)).toEqual([
      "github:mergetray/mergetray",
      "github:acme/studio-only",
      "repo:repo-studio-notes",
    ]);
    expect(
      eligibleMachinesForRepository(machines, choices, "github:mergetray/mergetray", locked),
    ).toEqual([locked]);

    // Even if the parent's machine isn't in connected machines (e.g. offline), keep it locked.
    const offlineLocked = { deviceId: "dev-offline" as const, name: "Mac Pro" };
    expect(eligibleMachinesForRepository(machines, [], null, offlineLocked)).toEqual([
      offlineLocked,
    ]);
  });
});
