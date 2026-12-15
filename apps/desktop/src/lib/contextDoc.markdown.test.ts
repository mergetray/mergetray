import { describe, expect, it } from "vitest";

import sample from "./fixtures/all-markdown.md?raw";
import {
  fromMarkdown,
  htmlToMarkdownInline,
  isBlank,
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

describe("HTML comments", () => {
  const md = [
    "Minor change to readme",
    "<!-- This is an auto-generated comment: release notes by coderabbit.ai -->",
    "<!-- coderabbit-ai-generated:v1 -->",
    "## Summary by CodeRabbit",
    "- **Documentation**",
    "<!--\nspans\nlines\n-->",
    "Last",
    "<!-- end of auto-generated comment: release notes by coderabbit.ai -->",
  ].join("\n\n");

  it("aren't shown in any block", () => {
    const blocks = fromMarkdown(md);
    expect(blocks.map((block) => [block.type, plainText(block.html)])).toEqual([
      ["p", "Minor change to readme"],
      ["h2", "Summary by CodeRabbit"],
      ["bullet", "Documentation"],
      ["p", "Last"],
      ["p", ""],
    ]);
  });

  it("are saved where they were", () => {
    expect(toMarkdown(fromMarkdown(md))).toBe(md);
  });

  it("are kept in a doc that is only comments", () => {
    const only = "<!-- Describe your change -->";
    const blocks = fromMarkdown(only);
    expect(blocks.map((block) => plainText(block.html))).toEqual([""]);
    expect(isBlank(blocks)).toBe(false);
    expect(toMarkdown(blocks)).toBe(only);
  });

  it("keeps escaped comment starts visible after saving", () => {
    const literal = "\\<!-- marker -->";
    expect(toMarkdown(fromMarkdown(literal))).toBe(literal);
  });

  it("stay text when other text shares their line", () => {
    const [block] = fromMarkdown("<!-- a --> b");
    expect(plainText(block?.html ?? "")).toBe("<!-- a --> b");
    const [interleaved] = fromMarkdown("<!-- a --> <!<!-- x -->-- y -->");
    expect(plainText(interleaved?.html ?? "")).toBe("<!-- a --> <!<!-- x -->-- y -->");
  });
});
