import { describe, expect, it } from "vitest";

import { parseInline, parseMarkdown } from "./markdown";

describe("parseInline", () => {
  it("keeps parentheses inside a Markdown link destination", () => {
    expect(parseInline("[notes](https://example.com/notes_(draft))")).toEqual([
      {
        kind: "link",
        text: "notes",
        href: "https://example.com/notes_(draft)",
        external: true,
      },
    ]);
  });

  it("unescapes punctuation in link and image destinations", () => {
    for (const marker of ["", "!"]) {
      expect(parseInline(`${marker}[Report](/tmp/report\\(final\\)\\_v2.png)`)).toEqual([
        {
          kind: marker === "!" ? "image" : "link",
          text: "Report",
          href: "/tmp/report(final)_v2.png",
          external: false,
        },
      ]);
    }
  });
});

describe("parseMarkdown", () => {
  it("reads a Linear issue description", () => {
    const text = [
      "## Problem",
      "",
      "The intent shows *raw* Markdown\\_characters\\_.",
      "",
      "* First",
      "  continued",
      "* Second",
      "  * Nested with [ENG-12](https://linear.app/x/issue/ENG-12)",
      "",
      "1. One",
      "2. Two",
      "",
      "- [ ] To do",
      "- [x] Done",
      "",
      "> Quoted",
      "lazily",
      "",
      "---",
      "",
      "![shot.png](https://uploads.linear.app/a.png)",
    ].join("\n");
    const text_ = (value: string) => ({ kind: "text", text: value });
    const paragraph = (value: string) => ({ kind: "paragraph", parts: [text_(value)] });
    expect(parseMarkdown(text)).toEqual([
      { kind: "heading", level: 2, parts: [text_("Problem")] },
      {
        kind: "paragraph",
        parts: [
          text_("The intent shows "),
          { kind: "emphasis", parts: [text_("raw")] },
          text_(" Markdown_characters_."),
        ],
      },
      {
        kind: "list",
        ordered: false,
        start: 1,
        items: [
          { checked: null, blocks: [paragraph("First\ncontinued")] },
          {
            checked: null,
            blocks: [
              paragraph("Second"),
              {
                kind: "list",
                ordered: false,
                start: 1,
                items: [
                  {
                    checked: null,
                    blocks: [
                      {
                        kind: "paragraph",
                        parts: [
                          text_("Nested with "),
                          {
                            kind: "link",
                            text: "ENG-12",
                            href: "https://linear.app/x/issue/ENG-12",
                            external: true,
                          },
                        ],
                      },
                    ],
                  },
                ],
              },
            ],
          },
        ],
      },
      {
        kind: "list",
        ordered: true,
        start: 1,
        items: [
          { checked: null, blocks: [paragraph("One")] },
          { checked: null, blocks: [paragraph("Two")] },
        ],
      },
      {
        kind: "list",
        ordered: false,
        start: 1,
        items: [
          { checked: false, blocks: [paragraph("To do")] },
          { checked: true, blocks: [paragraph("Done")] },
        ],
      },
      { kind: "quote", blocks: [paragraph("Quoted\nlazily")] },
      { kind: "rule" },
      {
        kind: "paragraph",
        parts: [
          {
            kind: "image",
            text: "shot.png",
            href: "https://uploads.linear.app/a.png",
            external: true,
          },
        ],
      },
    ]);
  });
});

describe("parseInline emphasis", () => {
  it("nests links in bold and leaves snake_case alone", () => {
    expect(parseInline("**[a](https://x.dev)** my_var_name ~~old~~ __new__")).toEqual([
      {
        kind: "strong",
        parts: [{ kind: "link", text: "a", href: "https://x.dev", external: true }],
      },
      { kind: "text", text: " my_var_name " },
      { kind: "strike", parts: [{ kind: "text", text: "old" }] },
      { kind: "text", text: " " },
      { kind: "strong", parts: [{ kind: "text", text: "new" }] },
    ]);
  });
});
