import { describe, expect, it } from "vitest";
import type { ItemStatus } from "../bindings/ItemStatus";
import type { SessionItem } from "../bindings/SessionItem";
import {
  describeActivity,
  describeTool,
  describeToolInProgress,
  turnActivity,
} from "./transcript";

const read = (path: string): SessionItem => ({
  type: "tool_call",
  name: "Read",
  status: "completed",
  detail: path,
});
const command = (text: string): SessionItem => ({
  type: "command",
  command: text,
  description: null,
  cwd: "/repo",
  status: "completed",
  exitCode: 0,
  output: "",
  outputTruncated: false,
});
const tool = (name: string, detail: string | null = null): SessionItem => ({
  type: "tool_call",
  name,
  status: "completed",
  detail,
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

describe("describeTool", () => {
  it("reads MergeTray's own tools as sentences, from Claude Code and Codex names", () => {
    expect(describeTool("mcp__mergetray__update_review_comment", null)).toEqual({
      verb: "Updated a review comment",
      subject: null,
      tag: null,
      quiet: false,
    });
    expect(describeTool("mergetray.edit_context", null)).toEqual({
      verb: "Edited the context doc",
      subject: null,
      tag: null,
      quiet: false,
    });
  });

  it("names an unknown MergeTray tool plainly", () => {
    expect(describeTool("mcp__mergetray__frobnicate_widgets", null)).toEqual({
      verb: "Frobnicate widgets",
      subject: null,
      tag: "mergetray",
      quiet: false,
    });
  });

  it("reads loading tools as quiet bookkeeping, listing the tools by name", () => {
    expect(
      describeTool(
        "ToolSearch",
        "select:mcp__mergetray__update_review_comment,Read,mergetray.read_context",
      ),
    ).toEqual({
      verb: "Loaded tools",
      subject: "update_review_comment, Read, read_context",
      tag: null,
      quiet: true,
    });
    expect(describeTool("ToolSearch", "notebook jupyter")).toEqual({
      verb: "Searched for tools",
      subject: "notebook jupyter",
      tag: null,
      quiet: true,
    });
  });

  it("cleans up other servers' tool names and tags them with the server", () => {
    expect(describeTool("mcp__browser__screenshot", null)).toEqual({
      verb: "Screenshot",
      subject: null,
      tag: "browser",
      quiet: false,
    });
    expect(describeTool("mcp__claude_ai_Gmail__send_message", "hello")).toEqual({
      verb: "Send message",
      subject: "hello",
      tag: "claude_ai_Gmail",
      quiet: false,
    });
    expect(describeTool("github.get_issue", null)).toEqual({
      verb: "Get issue",
      subject: null,
      tag: "github",
      quiet: false,
    });
  });

  it("keeps built-in tools as a verb and what they touched", () => {
    expect(describeTool("Read", "src/a.ts")).toEqual({
      verb: "Read",
      subject: "src/a.ts",
      tag: null,
      quiet: false,
    });
    expect(describeTool("TodoWrite", null)).toEqual({
      verb: "Used",
      subject: "TodoWrite",
      tag: null,
      quiet: false,
    });
    expect(describeTool("Bash", "ls")).toEqual({
      verb: "Used",
      subject: "ls",
      tag: "Bash",
      quiet: false,
    });
  });
});

describe("describeToolInProgress", () => {
  it("reads a running tool in the present tense", () => {
    expect(describeToolInProgress("mcp__mergetray__update_review_comment", null)).toBe(
      "Updating a review comment",
    );
    expect(describeToolInProgress("mergetray.add_context_comment", null)).toBe(
      "Commenting on the context doc",
    );
    expect(describeToolInProgress("ToolSearch", "select:mcp__mergetray__edit_context")).toBe(
      "Loading tools edit_context",
    );
    expect(describeToolInProgress("ToolSearch", "notebook")).toBe("Searching for tools notebook");
    expect(describeToolInProgress("Read", "src/a.ts")).toBe("Reading src/a.ts");
    expect(describeToolInProgress("Bash", "ls")).toBe("Using ls");
    expect(describeToolInProgress("TodoWrite", null)).toBe("Using TodoWrite");
  });

  it("keeps the server for other tools", () => {
    expect(describeToolInProgress("mcp__browser__screenshot", null)).toBe(
      "Using browser screenshot",
    );
    expect(describeToolInProgress("mcp__claude_ai_Gmail__send_message", "hello")).toBe(
      "Using claude_ai_Gmail send message hello",
    );
    expect(describeToolInProgress("mcp__mergetray__frobnicate_widgets", null)).toBe(
      "Using mergetray frobnicate widgets",
    );
  });
});

describe("describeActivity", () => {
  it("counts MergeTray actions by what they did and leaves out loading tools", () => {
    expect(
      describeActivity([
        tool("ToolSearch", "select:mcp__mergetray__update_review_comment"),
        command("cat a"),
        tool("mcp__mergetray__update_review_comment"),
        tool("mcp__mergetray__update_review_comment"),
        command("ls"),
      ]),
    ).toBe("Ran 2 commands, updated 2 review comments");
    expect(describeActivity([tool("mergetray.edit_context"), tool("mergetray.edit_context")])).toBe(
      "Edited the context doc",
    );
  });

  it("falls back to a count when many different MergeTray tools ran", () => {
    expect(
      describeActivity([
        tool("mergetray.edit_context"),
        tool("mergetray.read_context"),
        tool("mergetray.get_pull_request"),
      ]),
    ).toBe("Used 3 MergeTray tools");
  });

  it("names a group that only loaded tools", () => {
    expect(describeActivity([tool("ToolSearch", "select:Read")])).toBe("Loaded tools");
  });

  it("still counts other tools", () => {
    expect(describeActivity([read("a"), tool("mcp__browser__screenshot")])).toBe(
      "Read 1 file, used 1 tool",
    );
  });
});
