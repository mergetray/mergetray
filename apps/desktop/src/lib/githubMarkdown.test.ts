import { describe, expect, it } from "vitest";

import { parseMarkdown } from "./markdown";

import { githubMarkdown } from "./githubMarkdown";
import description from "./fixtures/coderabbit-description.md?raw";
import review from "./fixtures/coderabbit-review.md?raw";

describe("githubMarkdown", () => {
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

describe("a CodeRabbit review comment", () => {
  const rendered = githubMarkdown(review);
  const blocks = parseMarkdown(rendered);
  const inlines = (list: ReturnType<typeof parseMarkdown>): unknown[] =>
    list.flatMap((block) => {
      switch (block.kind) {
        case "paragraph":
        case "heading":
          return block.parts;
        case "details":
          return [...block.summary, ...inlines(block.blocks)];
        case "quote":
          return inlines(block.blocks);
        case "list":
          return block.items.flatMap((item) => inlines(item.blocks));
        case "code":
        case "rule":
        case "table":
          return [];
      }
    });

  it("hides HTML comments", () => {
    expect(rendered).not.toContain("<!--");
    expect(rendered).not.toContain("-->");
  });

  it("makes bold that starts with an icon bold", () => {
    const parts = inlines(blocks);
    for (const text of ["Minimal", "Low", "Recent review info"]) {
      expect(rendered).not.toContain(`** ${text}**`);
      expect(parts).toContainEqual({ kind: "strong", parts: [{ kind: "text", text }] });
    }
  });

  it("makes bold with attributes bold", () => {
    expect(rendered).not.toContain("<strong");
    expect(inlines(blocks)).toContainEqual({
      kind: "strong",
      parts: [{ kind: "text", text: "Autofix" }],
    });
  });
});

it("moves the space after a dropped icon outside the bold", () => {
  expect(githubMarkdown('Risk: <b><img src="x.svg" alt=""> Low</b> · up')).toBe(
    "Risk: **Low** · up",
  );
  expect(githubMarkdown('<strong title="Keep going">Autofix</strong> · Keep')).toBe(
    "**Autofix** · Keep",
  );
  expect(githubMarkdown('a<em class="x"> soft </em>b')).toBe("a *soft* b");
});

it("hides the HTML comments in a CodeRabbit pull request description", () => {
  const rendered = githubMarkdown(description);
  expect(rendered).not.toContain("<!--");
  expect(rendered).toContain("## Summary by CodeRabbit");
});

it("keeps the space between bold and a link or code next to it", () => {
  expect(githubMarkdown('See <a href="https://example.com">guide</a><strong> now</strong>.')).toBe(
    "See [guide](https://example.com) **now**.",
  );
  expect(githubMarkdown("<strong>Run </strong>`make`")).toBe("**Run** `make`");
});

it("keeps line breaks at the edges of bold", () => {
  const rendered = githubMarkdown("<strong>First<br><br></strong>\nSecond");
  expect(rendered).toMatch(/^\*\*First\*\*\n\n+Second$/);
  expect(parseMarkdown(rendered)).toHaveLength(2);
});

it("converts many unclosed tags in linear time", () => {
  // 50,000 unclosed tags take a quadratic pattern many seconds and a linear one milliseconds,
  // so the limit leaves room for a slow runner.
  const unclosed = [
    "<strong ",
    "<b ",
    "<em ",
    "<i ",
    "<img ",
    "<span ",
    "<dl ",
    "<h2 ",
    "<h2><details>",
    "<relative-time>",
    "<a ",
    "<a>",
    "<code ",
    "<code>",
    "<!--",
    '<a "',
    '<a ""',
    '<strong "',
    '<b x="<b "',
    '<code "',
    '<img "',
    "**<img ",
  ];
  for (const tag of unclosed) {
    const started = performance.now();
    githubMarkdown(tag.repeat(50_000));
    expect(performance.now() - started, tag).toBeLessThan(1_500);
  }
});

it("cleans CodeRabbit inline review comments with picture icons inside bold", () => {
  const input = [
    "<!-- coderabbit-ai-generated:v1 -->",
    "",
    '**<picture><img src="https://storage.googleapis.com/coderabbit_public_assets/review-comment-icons-v1/amber-16.svg" width="16" height="16" align="absmiddle" alt=""></picture> Minor** · **Data Integrity & Integration** · **Quick win**',
    "",
    "**Do not advance the resume cursor past unscanned events on shutdown.**",
    "",
    "Return `scan_after` as the resume cursor.",
    "",
    "<!-- fingerprinting:phantom:medusa:wombat62 -->",
    "",
    "<!-- This is an auto-generated comment by CodeRabbit -->",
  ].join("\n");
  const rendered = githubMarkdown(input);
  expect(rendered).not.toContain("<!--");
  expect(rendered).not.toContain("<picture");
  expect(rendered).not.toContain("<img");
  expect(rendered).toContain("**Minor** · **Data Integrity & Integration** · **Quick win**");
  const blocks = parseMarkdown(rendered);
  expect(blocks[0]).toMatchObject({
    kind: "paragraph",
    parts: [
      { kind: "strong", parts: [{ kind: "text", text: "Minor" }] },
      { kind: "text", text: " · " },
      { kind: "strong", parts: [{ kind: "text", text: "Data Integrity & Integration" }] },
      { kind: "text", text: " · " },
      { kind: "strong", parts: [{ kind: "text", text: "Quick win" }] },
    ],
  });
});

it("preserves HTML comments inside inline code while stripping comments outside code", () => {
  expect(githubMarkdown("Preserve `<!-- sentry -->` <!-- drop me --> end")).toBe(
    "Preserve `<!-- sentry -->`  end",
  );
  expect(githubMarkdown("Preserve <code><!-- sentry --></code> <!-- with `code` --> end")).toBe(
    "Preserve `<!-- sentry -->`  end",
  );
});

it("handles 4-backtick, tilde, and indented fences without leaking following HTML comments", () => {
  const nested = [
    "````markdown",
    "```rust",
    "let x = 1;",
    "```",
    "````",
    "",
    "<!-- cr-comment:v1:abc -->",
  ].join("\n");
  expect(githubMarkdown(nested)).not.toContain("cr-comment");

  const tilde = [
    "~~~html",
    "<div>expected</div>",
    "<!-- keep -->",
    "~~~",
    "",
    "<!-- drop -->",
  ].join("\n");
  const renderedTilde = githubMarkdown(tilde);
  expect(renderedTilde).toContain("<div>expected</div>");
  expect(renderedTilde).toContain("<!-- keep -->");
  expect(renderedTilde).not.toContain("<!-- drop -->");

  const indented = [
    "- Example:",
    "  ```rust",
    "  let x = 1;",
    "  ```",
    "",
    "```",
    "plain",
    "```",
    "",
    "<!-- trailing -->",
  ].join("\n");
  expect(githubMarkdown(indented)).not.toContain("trailing");
});

it("still converts tags whose content holds other tags", () => {
  expect(githubMarkdown('<a href="https://example.com"><b>Docs</b></a>')).toBe(
    "[**Docs**](https://example.com)",
  );
  const heading = "<h3><details><summary>Walkthrough</summary>\n\nText\n\n</details></h3>";
  expect(githubMarkdown(heading)).toContain("<details><summary>Walkthrough</summary>");
  const inner = "<h3><details><summary>X</summary><h4>Y</h4>\n\nText\n\n</details></h3>";
  expect(githubMarkdown(inner)).toContain("<details><summary>X</summary>");
  expect(githubMarkdown(inner)).not.toContain("### <details>");
  expect(githubMarkdown("A <!-- one --> B <!-- two --> C")).toBe("A  B  C");
});

it("reads tags whose quoted attributes hold angle brackets", () => {
  expect(githubMarkdown('<a href="https://example.com" title="a<b">Docs</a>')).toBe(
    "[Docs](https://example.com)",
  );
  expect(githubMarkdown('<strong title="1 < 2">Bold</strong> text')).toBe("**Bold** text");
  expect(githubMarkdown('<img alt="a<b" src="x.svg">Text')).toBe("Text");
  expect(githubMarkdown('<code title="a<b">x</code>')).toBe("`x`");
});
