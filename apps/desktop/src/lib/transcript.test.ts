import { describe, expect, it } from "vitest";
import type { ItemStatus } from "../bindings/ItemStatus";
import type { SessionItem } from "../bindings/SessionItem";
import { turnActivity } from "./transcript";

const read = (path: string): SessionItem => ({
  type: "tool_call",
  name: "Read",
  status: "completed",
  detail: path,
});
const command = (text: string): SessionItem => ({
  type: "command",
  command: text,
  cwd: "/repo",
  status: "completed",
  exitCode: 0,
  output: "",
  outputTruncated: false,
});
const tool = (name: string): SessionItem => ({
  type: "tool_call",
  name,
  status: "completed",
  detail: null,
});
const edit = (path: string, status: ItemStatus = "completed"): SessionItem => ({
  type: "file_change",
  changes: [{ path, kind: "update", additions: 2, deletions: 1, diff: null }],
  status,
});

describe("turnActivity", () => {
  it("is thinking before the agent has done anything", () => {
    expect(turnActivity([])).toEqual({ kind: "thinking" });
    expect(turnActivity([{ type: "reasoning", summary: "Hmm" }])).toEqual({ kind: "thinking" });
  });

  it("is updating context when its latest step edits the context doc or its comments", () => {
    for (const name of [
      "mcp__mergetray__edit_context",
      "mcp__mergetray__add_context_comment",
      "mergetray.edit_context_comment",
      "mergetray.add_context_image",
    ]) {
      expect(turnActivity([read("a.ts"), tool(name)])).toEqual({ kind: "updating_context" });
    }
  });

  it("is investigating again once tool calls follow a context update", () => {
    expect(
      turnActivity([tool("mcp__mergetray__edit_context"), read("a.ts"), command("git log")]),
    ).toEqual({ kind: "investigating", summary: "Read 1 file, ran 1 command" });
  });

  it("is editing even when the latest step updates the context", () => {
    expect(turnActivity([edit("a.ts"), tool("mergetray.add_context_comment")])).toEqual({
      kind: "editing",
      files: 1,
    });
  });

  it("ignores MergeTray's other tools", () => {
    expect(turnActivity([tool("mcp__mergetray__list_context_comments")])).toEqual({
      kind: "thinking",
    });
    expect(turnActivity([read("a.ts"), tool("mergetray.read_context")])).toEqual({
      kind: "investigating",
      summary: "Read 1 file",
    });
  });

  it("is investigating while the agent only reads, searches and runs commands", () => {
    expect(turnActivity([read("a.ts"), read("b.ts"), command("git log")])).toEqual({
      kind: "investigating",
      summary: "Read 2 files, ran 1 command",
    });
  });

  it("is planning once the agent writes a plan without changing files", () => {
    expect(turnActivity([read("a.ts"), { type: "plan", text: "1. Do it" }])).toEqual({
      kind: "planning",
    });
  });

  it("is investigating again once tool calls follow the plan", () => {
    expect(
      turnActivity([
        { type: "plan", text: "1. Look around" },
        { type: "reasoning", summary: "Hmm" },
        read("a.ts"),
        command("git log"),
      ]),
    ).toEqual({ kind: "investigating", summary: "Read 1 file, ran 1 command" });
  });

  it("stays planning when only thinking or messages follow the plan", () => {
    expect(
      turnActivity([
        read("a.ts"),
        { type: "plan", text: "1. Do it" },
        { type: "reasoning", summary: "Hmm" },
      ]),
    ).toEqual({ kind: "planning" });
  });

  it("is editing once the agent changes files, counting distinct files", () => {
    expect(
      turnActivity([
        read("a.ts"),
        { type: "plan", text: "1. Do it" },
        edit("a.ts"),
        edit("a.ts"),
        edit("b.ts", "in_progress"),
      ]),
    ).toEqual({ kind: "editing", files: 2 });
  });

  it("ignores declined edits", () => {
    expect(turnActivity([read("a.ts"), edit("a.ts", "declined")])).toEqual({
      kind: "investigating",
      summary: "Read 1 file",
    });
  });
});
