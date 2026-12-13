import { describe, expect, it } from "vitest";

import { fromMarkdown, toMarkdown } from "./contextDoc";
import { keepUntouched, lineDiff, mergeContext } from "./contextMerge";

const doc = (problem: string, approach: string) =>
  `## Problem\n\n${problem}\n\n## Approach\n\n${approach}`;

describe("merging a stale save into the newer context", () => {
  it("keeps both when each changed a different section", () => {
    const base = doc("Slow.", "Refresh all.");
    const mine = doc("Slow on bursts.", "Refresh all.");
    const theirs = doc("Slow.", "Debounce per stream.");
    expect(mergeContext(base, mine, theirs)).toBe(doc("Slow on bursts.", "Debounce per stream."));
  });

  it("refuses when both changed the same section differently", () => {
    const base = doc("Slow.", "Refresh all.");
    expect(mergeContext(base, doc("Slow.", "Mine."), doc("Slow.", "Theirs."))).toBeNull();
  });

  it("merges each issue's doc on its own", () => {
    const issue = (text: string) => `<!-- mergetray:issue a/b#1 -->\n${text}`;
    const base = `Own\n\n${issue("## Approach\n\nOld")}`;
    const mine = `Own, edited\n\n${issue("## Approach\n\nOld")}`;
    const theirs = `Own\n\n${issue("## Approach\n\nNew")}`;
    expect(mergeContext(base, mine, theirs)).toBe(`Own, edited\n\n${issue("## Approach\n\nNew")}`);
  });
});

describe("keeping the text of sections a person's save didn't touch", () => {
  // As an agent writes it: in Markdown the editor spells another way.
  const agents = "## Approach\n\n* Debounce\n* _per_ stream\nwrapped line";
  const saved = `## Problem\n\nSlow.\n\n${agents}`;
  // What the editor writes back for the same doc.
  const asTheEditorWrites = (text: string) => toMarkdown(fromMarkdown(text));

  it("keeps an untouched section exactly as it was written", () => {
    const edited = asTheEditorWrites(saved).replace("Slow.", "Slow on bursts.");
    expect(edited).not.toContain(agents);
    expect(keepUntouched(saved, edited)).toBe(`## Problem\n\nSlow on bursts.\n\n${agents}`);
  });
});

describe("a line diff between versions", () => {
  it("marks added and removed lines in order", () => {
    expect(lineDiff("a\nb\nc", "a\nc\nd")).toEqual([
      { kind: "same", text: "a" },
      { kind: "removed", text: "b" },
      { kind: "same", text: "c" },
      { kind: "added", text: "d" },
    ]);
  });
});
