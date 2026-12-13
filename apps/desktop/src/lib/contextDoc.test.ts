import { describe, expect, it } from "vitest";

import {
  decodeEntities,
  fromMarkdown,
  htmlToMarkdownInline,
  markdownToHtmlInline,
  plainText,
  toMarkdown,
} from "./contextDoc";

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
