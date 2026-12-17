import { describe, expect, it } from "vitest";

import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";
import { liveFiles, worktreeEdits, type LiveEdit } from "./liveEdits";

const added = (newLine: number, text: string): CodeLine => ({
  kind: "addition",
  oldLine: null,
  newLine,
  text,
});
const removed = (oldLine: number, text: string): CodeLine => ({
  kind: "deletion",
  oldLine,
  newLine: null,
  text,
});
const kept = (line: number, text: string): CodeLine => ({
  kind: "context",
  oldLine: line,
  newLine: line,
  text,
});
const file = (path: string, lines: CodeLine[], isNew = false): CodeFile => ({
  path,
  oldPath: null,
  isNew,
  staging: "unstaged",
  binary: false,
  conflicted: false,
  additions: lines.filter((line) => line.kind === "addition").length,
  deletions: lines.filter((line) => line.kind === "deletion").length,
  hunks: [{ header: "@@ -1 +1 @@", lines }],
  comments: [],
});

/** The edit at an index, which the test expects to be there. */
function nth(edits: readonly LiveEdit[], index: number): LiveEdit {
  const edit = edits[index];
  if (edit === undefined) throw new Error(`No edit ${String(index)}`);
  return edit;
}

const a1 = file("src/a.ts", [kept(1, "a"), removed(2, "old"), added(2, "first")]);
const a2 = file("src/a.ts", [
  kept(1, "a"),
  removed(2, "old"),
  added(2, "first"),
  added(3, "second"),
]);

describe("following edits in the worktree", () => {
  it("types lines that moved, matching what stayed in order", () => {
    const before = file("src/b.ts", [added(1, "x"), added(2, "}")], true);
    const after = file(
      "src/b.ts",
      [added(1, "}"), added(2, "y"), added(3, "x"), added(4, "}")],
      true,
    );
    const edit = nth(worktreeEdits([], [before], [after], 1000), 0);
    expect([...edit.settled].sort()).toEqual([2, 3]);
  });
});

describe("showing the file list while edits type out", () => {
  it("takes comments and staging from the list, not the version being typed", () => {
    const edits = worktreeEdits([], [a1], [a2], 1000);
    const listed: CodeFile = {
      ...a2,
      staging: "staged",
      comments: [
        {
          id: "c1",
          path: "src/a.ts",
          side: "new",
          line: 3,
          lineText: "second",
          anchor: 3,
          author: { type: "person" },
          severity: null,
          reviewId: null,
          body: "Why?",
          edited: false,
          status: "open",
          resolvedBy: null,
          fixingBy: null,
          createdAt: 0,
          replies: [],
          github: null,
        },
      ],
    };
    const [row] = liveFiles([listed], edits, 1000);
    expect(row?.live).toBe(nth(edits, 0));
    expect(row?.file.hunks).toBe(a2.hunks);
    expect(row?.file.comments).toBe(listed.comments);
    expect(row?.file.staging).toBe("staged");
  });
});
