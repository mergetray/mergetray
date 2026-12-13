// @vitest-environment happy-dom
import { Window } from "happy-dom";
import { expect, it } from "vitest";

import { isNode, isPointerEvent, windowOf } from "./realms";

// An undocked panel window runs the main window's code, but its events and
// nodes come from its own window, so `instanceof` against ours is false.
const otherWindow = () => new Window();

it("recognizes nodes from another window", () => {
  const view = otherWindow();
  const node = view.document.createElement("button");
  expect(isNode(node)).toBe(true);
  expect(isNode(document.createElement("div"))).toBe(true);
  expect(isNode(view)).toBe(false);
  expect(isNode(null)).toBe(false);
});

it("recognizes pointer events by their shape, not their window's class", () => {
  expect(isPointerEvent(new PointerEvent("pointerdown", { pointerId: 1 }))).toBe(true);
  expect(isPointerEvent(new MouseEvent("pointerdown"))).toBe(false);
  expect(isPointerEvent(new Event("dragstart"))).toBe(false);
});

it("finds the window a node is in", () => {
  const view = new Window();
  const node: unknown = view.document.createElement("div");
  if (!isNode(node)) throw new Error("not a node");
  expect(windowOf(node)).toBe(view);
  expect(windowOf(document.createElement("div"))).toBe(window);
});
