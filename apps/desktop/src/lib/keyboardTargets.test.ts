// @vitest-environment happy-dom
import { afterEach, expect, it } from "vitest";
import { isContentEditableTarget, isEditableTarget, openDialog } from "./keyboardTargets";

afterEach(() => {
  document.body.replaceChildren();
});

function dialog(attribute: "role" | "aria-modal"): HTMLElement {
  const element = document.createElement("div");
  if (attribute === "role") element.setAttribute("role", "dialog");
  else element.setAttribute("aria-modal", "true");
  const button = document.createElement("button");
  element.append(button);
  document.body.append(element);
  return element;
}

it("prefers the dialog that holds focus over the first in the DOM", () => {
  dialog("role");
  const second = dialog("aria-modal");
  second.querySelector("button")?.focus();
  expect(openDialog()).toBe(second);
});

it("treats contenteditable and its descendants as editable", () => {
  const editor = document.createElement("div");
  editor.contentEditable = "true";
  const inner = document.createElement("span");
  editor.append(inner);
  document.body.append(editor);
  expect(isEditableTarget(editor)).toBe(true);
  expect(isEditableTarget(inner)).toBe(true);
  expect(isContentEditableTarget(inner)).toBe(true);
});
