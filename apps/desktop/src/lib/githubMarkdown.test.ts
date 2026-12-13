import { describe, expect, it } from "vitest";

import { parseMarkdown } from "./markdown";

import { githubMarkdown } from "./githubMarkdown";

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
