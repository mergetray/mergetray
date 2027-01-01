import { expect, it } from "vitest";

import type { SessionItem } from "../bindings/SessionItem";
import prompts from "../../../../crates/core/src/prompts.rs?raw";
import { doingLine, latestDoing, TASK_NAMES, workingLabel } from "./mockWorking";

it("names each task as the core does", () => {
  // `Variant => "wire_name"` in the enum, `Self::Variant => "Name"` in `name()`.
  const wire = new Map<string, string>(
    Array.from(prompts.matchAll(/^\s+(\w+) => "([a-z_]+)",$/gmu), (m) => [m[1] ?? "", m[2] ?? ""]),
  );
  const names = Object.fromEntries(
    Array.from(prompts.matchAll(/^\s+Self::(\w+) => "([^"]+)",$/gmu), (m): [string, string] => [
      wire.get(m[1] ?? "") ?? "",
      m[2] ?? "",
    ]).filter(([kind]) => kind in TASK_NAMES),
  );
  expect(names).toEqual(TASK_NAMES);
});

const command = (command: string, description: string | null): SessionItem => ({
  type: "command",
  command,
  description,
  cwd: "/work",
  status: "in_progress",
  exitCode: null,
  output: "",
  outputTruncated: false,
});

it("reads an item as what the agent is doing, as the core does", () => {
  expect(
    doingLine({
      type: "tool_call",
      name: "Read",
      status: "completed",
      detail: "src/a/readiness.rs",
    }),
  ).toBe("Reading readiness.rs");
  expect(doingLine(command("cargo test -p mergetray-core", "Run the core tests"))).toBe(
    "Run the core tests",
  );
  expect(doingLine(command("ls", null))).toBe("Running a command");
  expect(
    doingLine({
      type: "agent_message",
      text: "Checking the tests. Then the docs.",
      finalAnswer: false,
    }),
  ).toBe("Checking the tests");
  expect(
    doingLine({
      type: "file_change",
      status: "completed",
      changes: [
        { path: "src/lib/tree.ts", kind: "update", additions: 1, deletions: 0, diff: null },
      ],
    }),
  ).toBe("Editing tree.ts");
  expect(doingLine({ type: "user_message", text: "hang" })).toBeNull();
});

it("says the step, then what the agent is doing, and falls back to the agent", () => {
  const fallback = "Claude Code is working";
  expect(workingLabel("Address comments", null, "Running the core tests", fallback)).toBe(
    "Address comments · running the core tests",
  );
  expect(workingLabel(null, "Address review", "README.md looks stale", fallback)).toBe(
    "Address review · README.md looks stale",
  );
  expect(workingLabel(null, null, "Reading tree.ts", fallback)).toBe("Reading tree.ts");
  expect(workingLabel("Build", null, null, fallback)).toBe("Build · Claude Code is working");
  expect(workingLabel(null, "Address review", null, fallback)).toBe(fallback);
});

it("reads MergeTray's own tools as what they do, as the core does", () => {
  const tool = (name: string): SessionItem => ({
    type: "tool_call",
    name,
    status: "completed",
    detail: null,
  });
  expect(doingLine(tool("mcp__mergetray__read_context"))).toBe("Reading the context doc");
  expect(doingLine(tool("mcp__mergetray__edit_context"))).toBe("Updating the context doc");
  expect(doingLine(tool("mcp__mergetray__start_building"))).toBe("Starting the build");
  expect(doingLine(tool("mcp__mergetray__get_stream"))).toBe("Checking the stream");
  expect(doingLine(tool("mcp__claude_ai_Docs__ToolSearch"))).toBeNull();
});

it("finds what the agent did before a run of tool lookups", () => {
  const read: SessionItem = {
    type: "tool_call",
    name: "Read",
    status: "completed",
    detail: "src/readiness.rs",
  };
  const lookup: SessionItem = {
    type: "tool_call",
    name: "ToolSearch",
    status: "completed",
    detail: null,
  };
  expect(latestDoing([read, ...Array.from({ length: 9 }, () => lookup)])).toBe(
    "Reading readiness.rs",
  );
  expect(latestDoing([lookup])).toBeNull();
});
