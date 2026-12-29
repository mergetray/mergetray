import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const source = readFileSync(new URL("./helper.js", import.meta.url), "utf8");

describe("what the helper changes in a page", () => {
  // React and other frameworks own the root's attributes. Changing them
  // before the page hydrates is a mismatch they won't patch up.
  it("never writes the root element's style attribute", () => {
    expect(source).not.toMatch(/\broot\.style\b/);
    expect(source).not.toMatch(/documentElement\.style\b/);
    expect(source).not.toMatch(/\broot\.setAttribute\(/);
  });

  it("keeps what it sets on the root in a style element of its own", () => {
    expect(source).toMatch(/createElement\("style"\)/);
  });
});

describe("hiding and locking a layer", () => {
  // Hiding and locking are the canvas's view of the page, not edits: they
  // never touch an element's style attribute, which edits are read from.
  it("marks the element with attributes of its own, styled from its own style element", () => {
    expect(source).toMatch(/data-mergetray-hidden/);
    expect(source).toMatch(/data-mergetray-locked/);
    expect(source).toMatch(/\[data-mergetray-hidden\][^{]*\{[^}]*visibility: hidden !important/);
    expect(source).toMatch(/\[data-mergetray-locked\][^{]*\{[^}]*pointer-events: none !important/);
    expect(source).not.toMatch(/style\.visibility\s*=/);
    expect(source).not.toMatch(/style\.pointerEvents\s*=/);
  });

  it("answers the canvas's view message and says so in the rows", () => {
    expect(source).toMatch(/data\.type === "view"/);
    expect(source).toMatch(/rows\.push\(\{[^}]*\bhidden\b[^}]*\blocked\b/);
  });
});

describe("highlighting where a token page's value is used", () => {
  // Like hiding and locking, the outline is the canvas's view of the page:
  // an attribute of its own, styled from the helper's style element.
  it("marks matching elements with an attribute of its own and clears it after", () => {
    expect(source).toMatch(/data\.type === "highlight"/);
    expect(source).toMatch(/data-mergetray-token/);
    expect(source).toMatch(/\[data-mergetray-token\][^{]*\{[^}]*outline:/);
    expect(source).toMatch(/removeAttribute\("data-mergetray-token"\)/);
  });
});
