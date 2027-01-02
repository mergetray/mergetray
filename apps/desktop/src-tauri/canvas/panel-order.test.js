// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import source from "./canvas.html?raw";

const page = new DOMParser().parseFromString(source, "text/html");

describe("the left panel", () => {
  it("has Screens, then Layers, then Design system last, pinned at the bottom (Sketches goes after Screens)", () => {
    const parts = [...page.getElementById("layers").children].filter((each) => each.matches("section, header, #tree")).map((each) => each.getAttribute("aria-label") ?? each.id ?? each.tagName);
    expect(parts).toEqual(["Screens", "", "Layers", "Design system"]);
    // The tree takes the room between, so the last section stays at the bottom.
    expect(source).toMatch(/#tree \{\s*position: relative; flex: 1;/);
    expect(source).toMatch(/#system \{[^}]*border-top:/);
  });

  it("starts Design system folded, and remembers it opened in the canvas's address", () => {
    expect(page.getElementById("system-toggle").getAttribute("aria-expanded")).toBe("false");
    expect(page.getElementById("system-list").hasAttribute("hidden")).toBe(true);
    // Nothing opens it by itself any more.
    expect(source).not.toMatch(/\$\("system-list"\)\.hidden = false/);
    expect(source).toMatch(/system: asked\.get\("system"\) === "1"/);
    expect(source).toMatch(/if \(state\.system\) next\.set\("system", "1"\);/);
  });
});
