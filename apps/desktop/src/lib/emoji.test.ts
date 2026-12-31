import { describe, expect, it } from "vitest";

import { emojiFor, expandShortcode } from "./emoji";

describe("emojiFor", () => {
  it("finds a shortcode by its name", () => {
    expect(emojiFor("100")).toBe("💯");
    expect(emojiFor("see_no_evil")).toBe("🙈");
    expect(emojiFor("-1")).toBe("👎");
  });

  it("accepts hyphens for underscores", () => {
    expect(emojiFor("see-no-evil")).toBe("🙈");
  });

  it("returns undefined for unknown names", () => {
    expect(emojiFor("not_an_emoji")).toBeUndefined();
    expect(emojiFor("constructor")).toBeUndefined();
  });
});

describe("expandShortcode", () => {
  it("replaces the shortcode that ends at the caret", () => {
    expect(expandShortcode("nice :100:", 10)).toEqual({ value: "nice 💯", caret: 7 });
  });

  it("keeps the text after the caret", () => {
    expect(expandShortcode("a :see-no-evil: b", 15)).toEqual({ value: "a 🙈 b", caret: 4 });
  });

  it("leaves unknown shortcodes and plain colons alone", () => {
    expect(expandShortcode("at 10:30:", 9)).toBeNull();
    expect(expandShortcode("a :nope:", 8)).toBeNull();
    expect(expandShortcode("note:", 5)).toBeNull();
  });

  it("needs the shortcode to start a word", () => {
    expect(expandShortcode("x:100:", 6)).toBeNull();
    expect(expandShortcode(":100:", 5)).toEqual({ value: "💯", caret: 2 });
  });
});
