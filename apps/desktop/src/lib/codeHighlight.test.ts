import { describe, expect, it } from "vitest";

import { highlightCode } from "./codeHighlight";

describe("code highlighting", () => {
  it("leaves plain text plain, escaped", () => {
    expect(highlightCode("<b>hi</b> & bye", "Plain text")).toEqual({
      html: "&lt;b&gt;hi&lt;/b&gt; &amp; bye",
      detected: null,
    });
  });
});
