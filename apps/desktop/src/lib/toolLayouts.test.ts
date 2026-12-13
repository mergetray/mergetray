// @vitest-environment happy-dom
import { beforeEach, expect, it } from "vitest";
import {
  forgetToolLayout,
  LEGACY_TOOL_LAYOUTS_KEY,
  rememberToolLayout,
  rememberedToolLayout,
  TOOL_LAYOUT_KEY,
} from "./toolLayouts";

beforeEach(() => {
  localStorage.clear();
});

it("keeps one layout for every stream", () => {
  rememberToolLayout("workflow", { first: true });
  rememberToolLayout("workflow", { second: true });
  expect(rememberedToolLayout("workflow")).toEqual({ second: true });
  forgetToolLayout("workflow");
  expect(rememberedToolLayout("workflow")).toBeNull();
});

it("starts from the most recently arranged stream's layout", () => {
  localStorage.setItem(
    LEGACY_TOOL_LAYOUTS_KEY,
    JSON.stringify([
      ["older", { workflow: { older: true } }],
      ["newer", { workflow: { newer: true } }],
      ["former-tab", { workflows: { former: true } }],
    ]),
  );
  expect(rememberedToolLayout("workflow")).toEqual({ newer: true });

  // Saving replaces the per-stream record.
  rememberToolLayout("workflow", { shared: true });
  expect(localStorage.getItem(LEGACY_TOOL_LAYOUTS_KEY)).toBeNull();
  expect(localStorage.getItem(TOOL_LAYOUT_KEY)).not.toBeNull();
  expect(rememberedToolLayout("workflow")).toEqual({ shared: true });
});

it("ignores damaged storage", () => {
  localStorage.setItem(TOOL_LAYOUT_KEY, "{damaged");
  localStorage.setItem(LEGACY_TOOL_LAYOUTS_KEY, "{damaged");
  expect(rememberedToolLayout("workflow")).toBeNull();
});
