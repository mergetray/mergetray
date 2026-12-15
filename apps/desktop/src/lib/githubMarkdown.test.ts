import { describe, expect, it } from "vitest";

import description from "./fixtures/coderabbit-description.md?raw";
import review from "./fixtures/coderabbit-review.md?raw";
import { githubMarkdown } from "./githubMarkdown";
import { parseMarkdown, type Block, type Inline } from "./markdown";

describe("githubMarkdown", () => {
  it("keeps spaces between emphasis and inline code or links", () => {
    expect(githubMarkdown('<code>a</code><b> b </b><a href="x">c</a><i> d </i>`e`')).toBe(
      "`a` **b** [c](x) *d* `e`",
    );
  });

  it("leaves code alone", () => {
    const code = '```html\n<a href="x">y</a>\n[ref]: #keep\n```\nUse `<br>` here.';
    expect(githubMarkdown(code)).toBe(code);
    expect(githubMarkdown("| `<br>` | <code>a<br>b</code> |")).toBe("| `<br>` | `a<br>b` |");
  });
});

it("keeps HTML breaks inside table cells on the same row", () => {
  const blocks = parseMarkdown(
    githubMarkdown(
      "| Test | Logs |\n| --- | --- |\n| `test`<br>failed | [View Logs](https://example.com) |",
    ),
  );
  expect(blocks).toMatchObject([
    {
      kind: "table",
      rows: [
        [
          [
            { kind: "code", text: "test" },
            { kind: "text", text: " failed" },
          ],
          [{ kind: "link", text: "View Logs" }],
        ],
      ],
    },
  ]);
});

it("parses nested disclosures without swallowing following content", () => {
  const blocks = parseMarkdown(
    githubMarkdown(
      "<details><summary>Review info</summary>\n\n<details open><summary>Run configuration</summary>\n\nInside\n</details>\n</details>\n\nAfter",
    ),
  );
  expect(blocks).toMatchObject([
    {
      kind: "details",
      open: false,
      summary: [{ kind: "text", text: "Review info" }],
      blocks: [
        {
          kind: "details",
          open: true,
          summary: [{ kind: "text", text: "Run configuration" }],
          blocks: [{ kind: "paragraph" }],
        },
      ],
    },
    { kind: "paragraph", parts: [{ kind: "text", text: "After" }] },
  ]);
});

it("cleans redundant status badge images in PR comment tables without dropping body images", () => {
  const table = [
    "| Project | Deployment | Status | Note |",
    "| --- | --- | --- | --- |",
    "| widgets | ![Ready](https://vercel.com/static/status/ready.svg) [Ready](https://vercel.com/acme/widgets/1) | ![Passing](https://example.com/pass.svg) Passing | [![Docs](https://example.com/badge.svg)](https://example.com/docs) |",
    "| api | ![](https://example.com/dot.svg) Deployed | ![Preview](https://example.com/shot.png) | Done |",
  ].join("\n");
  const blocks = parseMarkdown(
    githubMarkdown(`${table}\n\n![Screenshot](https://example.com/app.png)`),
  );
  expect(blocks).toMatchObject([
    {
      kind: "table",
      rows: [
        [
          [{ kind: "text", text: "widgets" }],
          [{ kind: "link", text: "Ready", href: "https://vercel.com/acme/widgets/1" }],
          [{ kind: "text", text: "Passing" }],
          [{ kind: "link", text: "Docs", href: "https://example.com/docs" }],
        ],
        [
          [{ kind: "text", text: "api" }],
          [{ kind: "text", text: "Deployed" }],
          [{ kind: "image", text: "Preview", href: "https://example.com/shot.png" }],
          [{ kind: "text", text: "Done" }],
        ],
      ],
    },
    {
      kind: "paragraph",
      parts: [{ kind: "image", text: "Screenshot", href: "https://example.com/app.png" }],
    },
  ]);
});

it("preserves inline code with pipes and avoids dropping non-duplicate table images", () => {
  expect(githubMarkdown("| `![alt](https://x.test/a.png) |  y` | z |")).toBe(
    "| `![alt](https://x.test/a.png) |  y` | z |",
  );
  const input = [
    "| Code | Link | Word |",
    "| --- | --- | --- |",
    "| `a  b` | ![app](https://x.test/shot.png) [Link](https://app.example.com) | ![ok](https://x.test/ok.png) Book |",
  ].join("\n");
  const blocks = parseMarkdown(githubMarkdown(input));
  expect(blocks).toMatchObject([
    {
      kind: "table",
      rows: [
        [
          [{ kind: "code", text: "a  b" }],
          [
            { kind: "image", text: "app", href: "https://x.test/shot.png" },
            { kind: "text", text: " " },
            { kind: "link", text: "Link", href: "https://app.example.com" },
          ],
          [
            { kind: "image", text: "ok", href: "https://x.test/ok.png" },
            { kind: "text", text: " Book" },
          ],
        ],
      ],
    },
  ]);
});

describe("CodeRabbit's markup", () => {
  it("bolds text after a dropped icon, without spaces inside the markers", () => {
    expect(githubMarkdown('<b><img src="https://x.test/i.svg" alt=""> Minimal</b>')).toBe(
      "**Minimal**",
    );
    expect(
      githubMarkdown(
        '<strong><picture><source srcset="https://x.test/d.svg"><img src="https://x.test/i.svg"></picture> Low</strong>',
      ),
    ).toBe("**Low**");
    expect(githubMarkdown("a<strong> b </strong>c")).toBe("a **b** c");
    expect(githubMarkdown("<b>Risk:</b> <b><img src=x> Low</b>")).toBe("**Risk:** **Low**");
  });

  it("bolds tags that have attributes", () => {
    expect(githubMarkdown('<strong title="Keep fixing">Autofix</strong> · Keep')).toBe(
      "**Autofix** · Keep",
    );
    expect(githubMarkdown('<em class="x">Note</em>')).toBe("*Note*");
  });

  it("drops emphasis tags that only contained images or whitespace", () => {
    expect(githubMarkdown('<strong><img src="x"></strong>')).toBe("");
    expect(githubMarkdown('Before <b><img src="x"> </b> after')).toBe("Before  after");
    expect(githubMarkdown('<em><picture><source srcset="a"><img src="b"></picture></em>')).toBe("");
    expect(githubMarkdown('<b><em><img src="x"></em></b>')).toBe("");
    expect(githubMarkdown("<b> </b>")).toBe("");
    const blocks = parseMarkdown(githubMarkdown('<strong><img src="x"></strong>\n\nBody'));
    expect(blocks).toEqual([{ kind: "paragraph", parts: [{ kind: "text", text: "Body" }] }]);
  });

  it("hides HTML comments in a description", () => {
    const shown = githubMarkdown(description);
    expect(shown).not.toContain("<!--");
    expect(parseMarkdown(shown)).toMatchObject([
      { kind: "paragraph", parts: [{ kind: "text", text: "Minor change to readme" }] },
      { kind: "heading", level: 2 },
      { kind: "list" },
    ]);
  });

  describe("a review comment", () => {
    const blocks = parseMarkdown(githubMarkdown(review));
    const summaries = allDetails(blocks).map((details) => details.summary);

    it("shows no raw HTML, comments or stray bold markers", () => {
      const text = allText(blocks);
      for (const raw of ["<!--", "-->", "**", "<strong", "<img", "<picture", "<dl", "<dd"])
        expect(text).not.toContain(raw);
    });

    it("bolds the risk labels that follow icons", () => {
      expect(summaries).toContainEqual([
        { kind: "strong", parts: [{ kind: "text", text: "Merge Risk:" }] },
        { kind: "text", text: " " },
        { kind: "strong", parts: [{ kind: "text", text: "Minimal" }] },
        { kind: "text", text: " · up to " },
        { kind: "code", text: "6fead" },
      ]);
      expect(summaries).toContainEqual([
        { kind: "strong", parts: [{ kind: "text", text: "Architecture risk:" }] },
        { kind: "text", text: " " },
        { kind: "strong", parts: [{ kind: "text", text: "Low" }] },
        { kind: "text", text: " · up to " },
        { kind: "code", text: "6fead" },
      ]);
      expect(summaries).toContainEqual([
        { kind: "strong", parts: [{ kind: "text", text: "Recent review info" }] },
      ]);
    });

    it("bolds the Autofix task", () => {
      const autofix = allLists(blocks)
        .flatMap((list) => list.items)
        .find((item) => allText(item.blocks).includes("Autofix"));
      expect(autofix).toMatchObject({
        checked: false,
        blocks: [
          {
            kind: "paragraph",
            parts: [
              { kind: "strong", parts: [{ kind: "text", text: "Autofix" }] },
              {
                kind: "text",
                text: " · Keep fixing CodeRabbit findings and required CI, and resolving merge conflicts",
              },
            ],
          },
        ],
      });
    });
  });
});

type Details = Extract<Block, { kind: "details" }>;
type List = Extract<Block, { kind: "list" }>;

function children(block: Block): Block[] {
  switch (block.kind) {
    case "details":
    case "quote":
      return block.blocks;
    case "list":
      return block.items.flatMap((item) => item.blocks);
    case "code":
    case "heading":
    case "paragraph":
    case "rule":
    case "table":
      return [];
  }
}

function everyBlock(blocks: readonly Block[]): Block[] {
  return blocks.flatMap((block) => [block, ...everyBlock(children(block))]);
}

const allDetails = (blocks: readonly Block[]) =>
  everyBlock(blocks).filter((block): block is Details => block.kind === "details");
const allLists = (blocks: readonly Block[]) =>
  everyBlock(blocks).filter((block): block is List => block.kind === "list");

function inlineText(parts: readonly Inline[]): string {
  return parts.map((part) => ("parts" in part ? inlineText(part.parts) : part.text)).join("");
}

function allText(blocks: readonly Block[]): string {
  return everyBlock(blocks)
    .map((block) => {
      switch (block.kind) {
        case "paragraph":
        case "heading":
          return inlineText(block.parts);
        case "details":
          return inlineText(block.summary);
        case "table":
          return [block.headers, ...block.rows].flat().map(inlineText).join(" ");
        case "code":
          return block.text;
        case "list":
        case "quote":
        case "rule":
          return "";
      }
    })
    .join("\n");
}
