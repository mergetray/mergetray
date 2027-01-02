import canvas from "../../src-tauri/canvas/canvas.html?raw";
import { expect, it } from "vitest";

import { canvasAddress, canvasCursor, canvasLook, canvasPage, resumedPage } from "./previewCanvas";

it("opens a page on the canvas and reads its address back", () => {
  const page = "http://localhost:5173/team?tab=people&x=1#top";
  const address = canvasAddress(4821, page, "viewport=tablet&full=1", "stream-1");
  expect(new URLSearchParams(new URL(address).hash.slice(1)).get("stream")).toBe("stream-1");
  expect(canvasPage(address, 4821)).toBe(page);
  expect(canvasLook(address, 4821)).toBe("viewport=tablet&full=1");
  expect(canvasLook(page, 4821)).toBeNull();
});

it("keeps the page and stream it's opened for, whatever is remembered", () => {
  const address = canvasAddress(4821, "http://localhost:5173/", "page=x&stream=y", "stream-1");
  expect(canvasPage(address, 4821)).toBe("http://localhost:5173/");
  expect(new URL(address).hash).toContain("stream=stream-1");
  expect(canvasLook(address, 4821)).toBe("");
});

it("uses the page's own host, so its sign-in cookies still count", () => {
  const host = (page: string) => new URL(canvasAddress(4821, page, "", "stream-1")).host;
  expect(host("http://localhost:5173/")).toBe("localhost:4821");
  expect(host("http://app.localhost:5173/")).toBe("app.localhost:4821");
  expect(host("http://127.0.0.1:5173/")).toBe("127.0.0.1:4821");
  expect(host("https://example.com/")).toBe("127.0.0.1:4821");
});

it("leaves every other address alone", () => {
  expect(canvasPage("http://localhost:5173/#page=http%3A%2F%2Fa.test%2F", 4821)).toBeNull();
  expect(canvasPage("https://example.com:4821/#page=http%3A%2F%2Fa.test%2F", 4821)).toBeNull();
  expect(canvasPage("http://localhost:4821/", 4821)).toBeNull();
  expect(canvasPage("http://localhost:4821/#page=javascript%3Aalert(1)", 4821)).toBeNull();
  expect(canvasPage("not an address", 4821)).toBeNull();
});

it("shows the same pointer as the canvas, its own Inspect arrow included", () => {
  expect(canvasCursor("zoom-in")).toBe("zoom-in");
  expect(canvas).toContain(`#space.inspect { cursor: ${canvasCursor("inspect")}; }`);
});

it("opens the page last shown on the same server, and the server's own otherwise", () => {
  expect(resumedPage("http://localhost:3000/pricing?plan=pro", "http://localhost:3000/")).toBe(
    "http://localhost:3000/pricing?plan=pro",
  );
  // Another server (a new port), or nothing remembered: its own address.
  expect(resumedPage("http://localhost:3001/pricing", "http://localhost:3000/")).toBe(
    "http://localhost:3000/",
  );
  expect(resumedPage(null, "http://localhost:3000/")).toBe("http://localhost:3000/");
  expect(resumedPage("", "http://localhost:3000/")).toBe("http://localhost:3000/");
  expect(resumedPage("javascript:alert(1)", "http://localhost:3000/")).toBe(
    "http://localhost:3000/",
  );
  expect(resumedPage("http://localhost:3000/pricing", "")).toBe("");
});
