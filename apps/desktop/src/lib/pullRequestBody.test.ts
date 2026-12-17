import { describe, expect, it } from "vitest";

import { fromMarkdown, toMarkdown } from "./contextDoc";
import { draftPullRequest } from "./pullRequestDraft";
import { editsLosslessly } from "./pullRequestBody";

const roundTrip = (markdown: string) => toMarkdown(fromMarkdown(markdown));

describe("editsLosslessly", () => {
  it("accepts an empty description", () => {
    expect(editsLosslessly("")).toBe(true);
  });

  it("accepts the template, whose headings sit right on their text", () => {
    const { body } = draftPullRequest({
      streamTitle: "Bigger PR dialog",
      intent: "## Approach\nUse the block editor.\n\n## Testing\nRan `pnpm test`.",
      commits: [{ title: "Grow the dialog" }],
      files: [{ path: "src/Modal.tsx", additions: 4, deletions: 1 }],
      issue: "#21",
    });
    expect(editsLosslessly(body)).toBe(true);
  });

  it("accepts the GitHub-flavored content agents write", () => {
    const body = [
      "## Summary",
      "Makes the dialog **larger** and adds a [Preview](https://example.com/docs) tab.",
      "",
      "## Changes",
      "- Adds a `large` modal size",
      "  - Nested under it",
      "1. First",
      "2. Second",
      "",
      "## Checklist",
      "- [x] Unit tests",
      "- [ ] Checked in the browser",
      "",
      "| File | Change |",
      "| --- | ---: |",
      "| `Modal.tsx` | +4 |",
      "",
      "```ts",
      "const size = 'large';",
      "",
      "export { size };",
      "```",
      "",
      "> A quoted note",
      "",
      "Closes #21",
    ].join("\n");
    expect(editsLosslessly(body)).toBe(true);
    // And the editor writes it back the same, apart from spacing between blocks.
    expect(roundTrip(body).replace(/\n\n/g, "\n")).toBe(body.replace(/\n\n/g, "\n"));
  });

  it("accepts Markdown the editor would only reformat, which GitHub shows the same", () => {
    // Other bullet markers, repeated numbers, compact table delimiters, and 4-space nesting.
    expect(editsLosslessly("* One\n* Two")).toBe(true);
    expect(editsLosslessly("1. One\n1. Two")).toBe(true);
    expect(editsLosslessly("| A | B |\n|---|---|\n| 1 | 2 |")).toBe(true);
    expect(editsLosslessly("- One\n    - Nested\n- Two")).toBe(true);
    expect(editsLosslessly("- One\n    - Nested\n        - Deeper")).toBe(true);
    expect(editsLosslessly("1. Parent\n    - Nested")).toBe(true);
    expect(editsLosslessly("- One\n  * Child\n- Two")).toBe(true);
    expect(editsLosslessly("* One\n\nParagraph\n\n- Two")).toBe(true);
    expect(editsLosslessly("## Files\n| A | B |\n|---|---|\n| 1 | 2 |")).toBe(true);
  });

  it("refuses list indentation changes that change nesting on GitHub", () => {
    // 6 spaces is 4 past `- `'s content column (paragraph continuation on GitHub, nested after write-back).
    expect(editsLosslessly("- Parent\n      - child")).toBe(false);
    // 1 space is before `- `'s content column (sibling on GitHub, nested after write-back).
    expect(editsLosslessly("- Parent\n - sibling")).toBe(false);
    // 2 spaces is before `1. `'s content column (sibling on GitHub, nested after write-back).
    expect(editsLosslessly("1. Parent\n  - sibling")).toBe(false);
  });

  it("refuses adjacent lists with different bullet markers, which write-back would merge", () => {
    expect(editsLosslessly("- One\n\n* Two")).toBe(false);
    expect(editsLosslessly("- One\n* Two")).toBe(false);
    expect(editsLosslessly("- Parent\n  - A\n  * B")).toBe(false);
  });

  it("accepts the description an agent writes, with a compact table and nested bold bullets", () => {
    const body = [
      "## Summary",
      "",
      "Lets the Create PR dialog edit descriptions in Preview.",
      "",
      "| Area | Change |",
      "|---|---|",
      "| `pullRequestBody.ts` | Compares rendered structure |",
      "| `DescriptionEditor.tsx` | No change |",
      "",
      "## Changes",
      "",
      "- **Guard**",
      "    - **Line count:** still catches wrapped paragraphs",
      "    - **Spacing:** still catches loose lists",
      "- **Tests**",
      "    - Runs `pnpm vitest run`",
    ].join("\n");
    expect(editsLosslessly(body)).toBe(true);
  });

  it("refuses a soft-wrapped paragraph, which GitHub shows on two lines and the editor joins", () => {
    expect(editsLosslessly("A paragraph that\nwraps onto a second line.")).toBe(false);
  });

  it("refuses a setext heading, which a blank line would split into a paragraph and a rule", () => {
    // GitHub reads `Some context` as a heading; with a blank line after it, it's a paragraph.
    expect(editsLosslessly("Some context\n---\n\n## Next")).toBe(false);
    expect(editsLosslessly("Some context\n---\n## Next")).toBe(false);
    expect(editsLosslessly("Some context\n===\n\n## Next")).toBe(false);
  });

  it("refuses a line GitHub would join to the block above it", () => {
    // A lazy continuation of the quote, and an extra row of the table.
    expect(editsLosslessly("> A quoted note\nCloses #21")).toBe(false);
    expect(editsLosslessly("| A | B |\n| --- | --- |\n| 1 | 2 |\nCloses #21")).toBe(false);
  });

  it("refuses text the editor would escape, which GitHub shows differently", () => {
    // A reference link: the editor doesn't know it, and writes its brackets back escaped.
    expect(editsLosslessly("See [the design][1].\n\n[1]: https://example.com/design")).toBe(false);
  });

  it("refuses a loose list, which the editor would write tight", () => {
    expect(editsLosslessly("- One\n\n- Two")).toBe(false);
    expect(editsLosslessly("1. One\n\n2. Two")).toBe(false);
    expect(editsLosslessly("- One\n\n  - Nested")).toBe(false);
    // A tight list keeps its spacing.
    expect(editsLosslessly("- One\n- Two")).toBe(true);
  });

  it("accepts a rule that stands apart from the paragraph above it", () => {
    expect(editsLosslessly("Some context\n\n---\n\n## Next")).toBe(true);
  });

  it("checks what's inside a collapsible section, which the editor writes back on its own", () => {
    expect(
      editsLosslessly("<details open>\n<summary>More</summary>\n\n- One\n\n- Two\n\n</details>"),
    ).toBe(false);
    expect(
      editsLosslessly("<details>\n<summary>More</summary>\n\n- One\n\n- Two\n\n</details>"),
    ).toBe(false);
    expect(
      editsLosslessly("<details open>\n<summary>More</summary>\n\n- One\n- Two\n\n</details>"),
    ).toBe(true);
  });
});
