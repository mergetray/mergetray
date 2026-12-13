// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";

import { fileDropOn } from "./fileDropTarget";

/** A doc 1000px tall inside a scroll area showing 100–400 of the window. */
function scrolledDoc() {
  const scroll = document.body.appendChild(document.createElement("div"));
  scroll.className = "stream-tab-scroll";
  scroll.getBoundingClientRect = () => new DOMRect(0, 100, 400, 300);
  const doc = scroll.appendChild(document.createElement("div"));
  doc.getBoundingClientRect = () => new DOMRect(0, -200, 400, 1000);
  return doc;
}

afterEach(() => {
  document.body.replaceChildren();
});

it("takes a drop on the visible part of the doc", () => {
  expect(fileDropOn(scrolledDoc(), 50, 250)).toBe(true);
});

it("ignores a drop on the doc below or above its visible area", () => {
  const doc = scrolledDoc();
  expect(fileDropOn(doc, 50, 600)).toBe(false);
  expect(fileDropOn(doc, 50, 50)).toBe(false);
});

it("ignores a drop beside the doc", () => {
  expect(fileDropOn(scrolledDoc(), 500, 250)).toBe(false);
});

it("uses the doc's own box when it doesn't scroll", () => {
  const doc = document.body.appendChild(document.createElement("div"));
  doc.getBoundingClientRect = () => new DOMRect(0, 0, 400, 200);
  expect(fileDropOn(doc, 50, 150)).toBe(true);
  expect(fileDropOn(doc, 50, 250)).toBe(false);
});

it("ignores drops on this window while the doc is in an undocked window", () => {
  const other = document.implementation.createHTMLDocument("Panel");
  const doc = other.body.appendChild(other.createElement("div"));
  doc.getBoundingClientRect = () => new DOMRect(0, 0, 400, 200);
  expect(fileDropOn(doc, 50, 150)).toBe(false);
});
