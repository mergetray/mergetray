import { describe, expect, it } from "vitest";

import sample from "./fixtures/all-markdown.md?raw";
import {
  fromMarkdown,
  htmlToMarkdownInline,
  markdownToHtmlInline,
  plainText,
  toMarkdown,
  type Block,
} from "./contextDoc";

const shape = (blocks: Block[]) => blocks.map((block) => ({ ...block, id: "" }));

describe("the full markdown sample", () => {
  const blocks = fromMarkdown(sample);

  it("saves to markdown that reads back the same", () => {
    const saved = toMarkdown(blocks);
    expect(shape(fromMarkdown(saved))).toEqual(shape(blocks));
    expect(toMarkdown(fromMarkdown(saved))).toBe(saved);
  });
});

describe("saving markdown", () => {
  it("writes tables with alignment and escaped pipes", () => {
    const md = "| A | B |\n| :--- | ---: |\n| x \\| y | **2** |";
    const [table] = fromMarkdown(md);
    expect(table?.rows[1]?.map(plainText)).toEqual(["x | y", "2"]);
    expect(toMarkdown(fromMarkdown(md))).toBe(md);
  });

  it("escapes text that would otherwise read as markdown", () => {
    expect(htmlToMarkdownInline("2 * 3 and `x` [y]")).toBe("2 \\* 3 and \\`x\\` \\[y]");
    expect(markdownToHtmlInline("2 \\* 3 and \\`x\\` \\[y]")).toBe("2 * 3 and `x` [y]");
    expect(toMarkdown(fromMarkdown("\\# not a heading"))).toBe("\\# not a heading");
  });

  describe("indented code", () => {
    it("leaves a paragraph's continuation lines and a list's contents alone", () => {
      expect(fromMarkdown("Text\n    more\n    still").map((b) => b.type)).toEqual(["p", "p"]);
      expect(fromMarkdown("- Item\n\n    more\n    still").map((b) => b.type)).toEqual([
        "bullet",
        "p",
      ]);
      expect(fromMarkdown("- Item\n    - Nested\n    - Too").map((b) => b.type)).toEqual([
        "bullet",
        "bullet",
        "bullet",
      ]);
    });
  });
});
