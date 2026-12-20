import canvas from "../../src-tauri/canvas/canvas.html?raw";
import { expect, it } from "vitest";

import { canvasAddress, canvasCursor, canvasDevice, canvasPage } from "./previewCanvas";

it("opens a page on the canvas and reads its address back", () => {
  const page = "http://localhost:5173/team?tab=people&x=1#top";
  const address = canvasAddress(4821, page, "tablet", "stream-1");
  expect(new URLSearchParams(new URL(address).hash.slice(1)).get("stream")).toBe("stream-1");
  expect(canvasPage(address, 4821)).toBe(page);
  expect(canvasDevice(address, 4821)).toBe("tablet");
  expect(canvasDevice(page, 4821)).toBeNull();
  expect(canvasDevice(address.replace("tablet", "watch"), 4821)).toBeNull();
});

it("uses the page's own host, so its sign-in cookies still count", () => {
  const host = (page: string) => new URL(canvasAddress(4821, page, "desktop", "stream-1")).host;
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
