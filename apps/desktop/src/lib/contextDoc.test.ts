import { describe, expect, it } from "vitest";

import {
  decodeEntities,
  fromMarkdown,
  htmlToMarkdownInline,
  markdownToHtmlInline,
  plainText,
  toMarkdown,
} from "./contextDoc";
import description from "./fixtures/coderabbit-description.md?raw";

describe("inline formatting", () => {
  it("escapes HTML in plain text and decodes it again", () => {
    const html = markdownToHtmlInline('a < b & "c"');
    expect(html).toBe("a &lt; b &amp; &quot;c&quot;");
    expect(plainText(html)).toBe('a < b & "c"');
    expect(htmlToMarkdownInline(html)).toBe('a < b & "c"');
  });

  it("drops links that aren't web or mail links", () => {
    expect(markdownToHtmlInline("[x](javascript:alert(1))")).toBe("[x](javascript:alert(1))");
  });

  it("decodes valid numeric entities and leaves out-of-range or surrogate entities intact", () => {
    expect(decodeEntities("&#39;&#x27;&#x1F600;&#x10ffff;")).toBe(
      `''😀${String.fromCodePoint(0x10ffff)}`,
    );
    expect(decodeEntities("&#99999999;")).toBe("&#99999999;");
    expect(decodeEntities("&#x110000;")).toBe("&#x110000;");
    expect(decodeEntities("&#x999999999999999999999999;")).toBe("&#x999999999999999999999999;");
    expect(decodeEntities("&#xd800;&#57343;")).toBe("&#xd800;&#57343;");
    expect(plainText("bad &#99999999; and &#x110000;")).toBe("bad &#99999999; and &#x110000;");
  });
});

describe("blocks and markdown", () => {
  it("round-trips every kind of block", () => {
    const md = [
      "# Title",
      "## Problem",
      "### Detail",
      "Plain text with **bold**",
      "- one\n  - nested\n\n1. first\n2. second\n\n- [ ] todo\n- [x] done",
      "> quoted",
      "> ⚠️ watch out",
      "```ts\nconst a = 1;\n\nconst b = 2;\n```",
      "---",
      "![diagram](https://example.com/a.png)",
    ].join("\n\n");
    const blocks = fromMarkdown(md);
    expect(blocks.map((b) => b.type)).toEqual([
      "h1",
      "h2",
      "h3",
      "p",
      "bullet",
      "bullet",
      "numbered",
      "numbered",
      "todo",
      "todo",
      "quote",
      "callout",
      "code",
      "divider",
      "image",
    ]);
    expect(blocks[5]?.lvl).toBe(1);
    expect(blocks[9]?.checked).toBe(true);
    expect(blocks[11]?.emoji).toBe("⚠️");
    expect(blocks[12]?.lang).toBe("TypeScript");
    expect(plainText(blocks[12]?.html ?? "")).toBe("const a = 1;\n\nconst b = 2;");
    expect(blocks[14]?.src).toBe("https://example.com/a.png");
    expect(toMarkdown(blocks)).toBe(md);
  });
});

describe("HTML comments", () => {
  it("are hidden in the blocks but kept in the markdown", () => {
    const markdown = [
      "Intro",
      "",
      "<!-- This is an auto-generated comment: release notes by coderabbit.ai -->",
      "<!-- coderabbit-ai-generated:v1 -->",
      "",
      "## Summary by CodeRabbit",
      "",
      "- Item",
      "<!-- between -->",
      "- Next",
      "",
      "<!--",
      "spans lines",
      "-->",
      "Last",
      "",
      "<!-- end of auto-generated comment: release notes by coderabbit.ai -->",
    ].join("\n");
    const blocks = fromMarkdown(markdown);
    expect(blocks.map((b) => [b.type, plainText(b.html)])).toEqual([
      ["p", "Intro"],
      ["h2", "Summary by CodeRabbit"],
      ["bullet", "Item"],
      ["bullet", "Next"],
      ["p", "Last"],
      ["p", ""],
    ]);
    expect(toMarkdown(blocks)).toBe(markdown);
  });

  it("keep a CodeRabbit pull request description's markers", () => {
    const saved = toMarkdown(fromMarkdown(description));
    const markers = (text: string) => text.match(/<!--[\s\S]*?-->/g);
    expect(markers(saved)).toEqual(markers(description));
    expect(fromMarkdown(description).some((b) => b.html.includes("&lt;!--"))).toBe(false);
  });

  it("interrupt a paragraph", () => {
    const blocks = fromMarkdown("One\n<!-- note -->\nTwo");
    expect(blocks.map((b) => plainText(b.html))).toEqual(["One", "Two"]);
    expect(toMarkdown(blocks)).toBe("One\n<!-- note -->\nTwo");
  });

  it("are kept in a doc that is only a comment", () => {
    expect(toMarkdown(fromMarkdown("<!-- only -->"))).toBe("<!-- only -->");
  });

  it("leave text after the close visible, on the same line", () => {
    const markdown = "<!-- note --> Visible text\n\nIntro\n\n<!--\nspans\nlines\n-->**Bold** after";
    const blocks = fromMarkdown(markdown);
    expect(blocks.map((b) => plainText(b.html))).toEqual(["Visible text", "Intro", "Bold after"]);
    expect(blocks.some((b) => b.hidden.includes("Visible"))).toBe(false);
    expect(toMarkdown(blocks)).toBe(markdown);
  });

  it("read several comments on one line, then the text after them", () => {
    const markdown = "<!-- a --> <!-- b -->Text";
    const blocks = fromMarkdown(markdown);
    expect(blocks.map((b) => plainText(b.html))).toEqual(["Text"]);
    expect(toMarkdown(blocks)).toBe(markdown);
  });

  it("are hidden inside a block's text, and kept where they were", () => {
    const markdown = [
      "Intro <!-- marker --> tail",
      "",
      "## Title <!-- in heading -->",
      "",
      "- Item <!-- a --> end",
      "",
      "> Quote <!-- q -->",
      "",
      "Code `<!-- literal -->` stays",
    ].join("\n");
    const blocks = fromMarkdown(markdown);
    expect(blocks.map((b) => plainText(b.html))).toEqual([
      "Intro  tail",
      "Title ",
      "Item  end",
      "Quote ",
      "Code <!-- literal --> stays",
    ]);
    expect(toMarkdown(blocks)).toBe(markdown);
  });

  it("that HTML would close early stay text", () => {
    const html = markdownToHtmlInline("<!-- a --!><img src=x onerror=alert(1)> -->");
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<!--");
  });

  it("that don't close are read in linear time", () => {
    // 20,000 openers take a quadratic scan seconds and a linear one milliseconds.
    for (const text of ["x " + "<!--".repeat(20_000), "x " + "<!--".repeat(20_000) + "-->"]) {
      const started = performance.now();
      markdownToHtmlInline(text);
      expect(performance.now() - started).toBeLessThan(1_500);
    }
  });

  it("typed as text stay text", () => {
    const typed = "x &lt;!-- not hidden --&gt; y";
    expect(markdownToHtmlInline(htmlToMarkdownInline(typed))).toBe(typed);
  });
});
