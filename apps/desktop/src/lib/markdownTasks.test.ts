import { describe, expect, it } from "vitest";

import { parseMarkdown, type Block } from "./markdown";
import { taskBoxes } from "./markdownTasks";

/** Each task's checked state, in the order the parser shows them. */
function parsedTasks(blocks: readonly Block[]): boolean[] {
  return blocks.flatMap((block) => {
    if (block.kind === "list")
      return block.items.flatMap((item) => [
        ...(item.checked === null ? [] : [item.checked]),
        ...parsedTasks(item.blocks),
      ]);
    if (block.kind === "quote" || block.kind === "details") return parsedTasks(block.blocks);
    return [];
  });
}

const marks = (text: string) => taskBoxes(text).map((at) => text.charAt(at));

describe("taskBoxes", () => {
  it("finds each box's mark, in the order the parser shows the tasks", () => {
    const text = [
      "Plan:",
      "",
      "- [ ] Read",
      "  - [x] Nested",
      "1. [X] Ordered",
      "> - [ ] Quoted",
      "",
      "<details><summary>More</summary>",
      "",
      "* [ ] Folded",
      "",
      "</details>",
      "",
      "\t- [x] Tabbed",
    ].join("\n");
    expect(marks(text)).toEqual([" ", "x", "X", " ", " ", "x"]);
    expect(parsedTasks(parseMarkdown(text))).toEqual(marks(text).map((mark) => mark !== " "));
  });

  it("skips code and text that only looks like a box", () => {
    const text = [
      "```",
      "- [ ] in code",
      "```",
      "> ~~~",
      "> - [ ] quoted code",
      "> ~~~",
      "Say [ ] or - [x] inline.",
      "- [ ]",
      "-[ ] no gap",
      "- [x] real",
    ].join("\n");
    expect(marks(text)).toEqual([" ", "x"]);
    expect(parsedTasks(parseMarkdown(text))).toEqual([false, true]);
  });

  it("counts offsets in the original text, with Windows line endings", () => {
    const text = "a\r\n- [ ] b\r\n- [x] c";
    expect(marks(text)).toEqual([" ", "x"]);
  });
});
