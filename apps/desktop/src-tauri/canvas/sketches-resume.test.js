// @vitest-environment happy-dom
import { beforeAll, describe, expect, it } from "vitest";
import "./board.js";
import "./toolbar.js";

// The Design tab opened again: the canvas's address says which sketch was open when it was left.
const STREAM = "01a2c110-906e-7627-9d3d-8c87627d2e81";
const SKETCH = { id: "s1", repositoryId: "r1", key: "ideas", name: "Ideas", position: 0, madeInStreamId: STREAM, madeIn: "Pricing", openInStreamId: STREAM, openIn: "Pricing", shared: false };
const ELSEWHERE = { ...SKETCH, id: "s2", key: "later", name: "Later", position: 1, openInStreamId: "another", openIn: "Billing" };
const asked = [];

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));

async function start(sketch) {
  document.body.innerHTML = `
    <div id="space"></div>
    <aside id="layers"><section aria-label="Screens"><div id="pages"></div></section><div id="tree"><div id="rows"></div></div></aside>
    <aside id="properties"><header><h2 id="what"></h2></header><div id="sections"></div></aside>`;
  window.mergetrayCanvas = { useBoard: () => {}, checkStep: (edit, changes) => changes, colorSection: () => null };
  location.hash = `#page=${encodeURIComponent("http://localhost:3000/")}&stream=${STREAM}&sketch=${sketch}`;
  globalThis.fetch = async (url, options = {}) => {
    const body = options.body ? JSON.parse(options.body) : null;
    const answer = (value) => new Response(JSON.stringify(value), { status: 200 });
    if (String(url).startsWith("/open")) return new Response("");
    asked.push(body);
    if (body.ask === "list") return answer([SKETCH, ELSEWHERE]);
    if (body.ask === "board") return answer({ sketch: SKETCH, route: "/mergetray/drafts/ideas", renderable: true, drafts: [] });
    return new Response("No.", { status: 422 });
  };
}

describe("opening the canvas where it was left", () => {
  beforeAll(async () => {
    Object.defineProperty(window, "mergetrayCanvasKey", { value: "key" });
    await start("s1");
    await import("./sketches.js");
    // The canvas's own script rewrites the address as it starts, without the sketch.
    history.replaceState(null, "", `#page=${encodeURIComponent("http://localhost:3000/")}&stream=${STREAM}`);
    await settle();
    await settle();
  });

  it("opens the sketch that was open, and says so in the address again", () => {
    expect(asked.filter((body) => body.ask === "board").map((body) => body.sketchId)).toEqual(["s1"]);
    expect(document.body.classList.contains("sketching")).toBe(true);
    expect(new URLSearchParams(location.hash.slice(1)).get("sketch")).toBe("s1");
  });

  it("forgets it once the sketch is left for a screen", () => {
    const screen = document.createElement("button");
    screen.dataset.route = "/";
    document.getElementById("layers").append(screen);
    screen.click();
    expect(document.body.classList.contains("sketching")).toBe(false);
    expect(new URLSearchParams(location.hash.slice(1)).has("sketch")).toBe(false);
  });
});
