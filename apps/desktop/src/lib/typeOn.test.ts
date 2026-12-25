import { describe, expect, it } from "vitest";
import { advance, revealed, tidyTail, type Typing } from "./typeOn";

const play = (typing: Typing, length: number, ms: number, step = 16) => {
  let at = typing;
  for (let time = 0; time < ms; time += step) at = advance(at, length, step);
  return at;
};

describe("advance", () => {
  it("speeds up with the text left to show, and starts gently", () => {
    const short = play({ shown: 0, speed: 0 }, 60, 200);
    const long = play({ shown: 0, speed: 0 }, 3000, 200);
    expect(short.shown).toBeGreaterThan(0);
    expect(long.shown).toBeGreaterThan(short.shown);
    const first = advance({ shown: 0, speed: 0 }, 3000, 16);
    const second = advance(first, 3000, 16);
    expect(second.shown - first.shown).toBeGreaterThan(first.shown);
  });

  it("types a long reply that arrived whole within a few seconds, and never overshoots", () => {
    expect(play({ shown: 0, speed: 0 }, 4000, 3000).shown).toBe(4000);
    expect(advance({ shown: 9, speed: 500 }, 10, 1000)).toEqual({ shown: 10, speed: 0 });
  });

  it("doesn't leap after a pause, such as a hidden window", () => {
    const next = advance({ shown: 0, speed: 0 }, 4000, 60_000);
    expect(next.shown).toBeLessThan(400);
  });
});

describe("revealed", () => {
  it("shows whole words", () => {
    expect(revealed("Hello brave world", 8, false)).toBe("Hello");
    expect(revealed("Hello brave world", 11, false)).toBe("Hello brave");
  });

  it("holds the last word until it's finished", () => {
    expect(revealed("Hello bra", 9, false)).toBe("Hello");
    expect(revealed("Hello brave", 11, true)).toBe("Hello brave");
  });

  it("doesn't wait for spaces in text without them", () => {
    expect(revealed("你好世界", 2, false)).toBe("你好");
    const path = "a".repeat(80);
    expect(revealed(path, 60, false)).toBe("a".repeat(60));
  });

  it("returns finished text untouched", () => {
    const text = "**odd * text `\n";
    expect(revealed(text, text.length, true)).toBe(text);
  });
});

describe("tidyTail", () => {
  it.each([
    ["Some **bold wo", "Some **bold wo**"],
    ["Some **", "Some"],
    ["Run `pnpm te", "Run `pnpm te`"],
    ["Run `", "Run"],
    ["An *itali", "An *itali*"],
    ["Gone ~~old", "Gone ~~old~~"],
    ["**bold `co", "**bold `co`**"],
  ])("closes what's still open: %s", (text, tidy) => {
    expect(tidyTail(text)).toBe(tidy);
  });

  it.each([
    ["See [the do", "See the do"],
    ["See [the docs](https://exa", "See the docs"],
    ["See [the docs](https://example.com)", "See [the docs](https://example.com)"],
  ])("shows a link's words until its address is there: %s", (text, tidy) => {
    expect(tidyTail(text)).toBe(tidy);
  });

  it.each([
    ["Intro\n\n-", "Intro"],
    ["Intro\n\n2.", "Intro"],
    ["Intro\n\n##", "Intro"],
    ["- One\n- [", "- One"],
    ["Intro\n\n```t", "Intro"],
    ["```ts\nconst a = 1;\n``", "```ts\nconst a = 1;"],
    ["Intro\n\n| A | B |", "Intro"],
    ["Intro\n\n| A | B |\n| --- |", "Intro"],
    ["| A | B |\n| - | - |\n| 1 | 2 |\n| 3", "| A | B |\n| - | - |\n| 1 | 2 |"],
  ])("holds back markup until it can be shown: %s", (text, tidy) => {
    expect(tidyTail(text)).toBe(tidy);
  });

  it.each(["2 * 3 and snake_case_name", "```ts\nconst a = `x", "Done.", "`a` and **b**"])(
    "leaves ordinary text alone: %s",
    (text) => {
      expect(tidyTail(text)).toBe(text);
    },
  );
});
