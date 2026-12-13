// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useGlobalKeydown } from "./useGlobalKeydown";

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => {
    root.unmount();
  });
  host.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function keydownCalls(spy: { mock: { calls: unknown[][] } }): unknown[][] {
  return spy.mock.calls.filter(([type]) => type === "keydown");
}

function Probe({
  value,
  seen,
  enabled = true,
  capture = false,
  target = "window",
}: {
  value: number;
  seen: number[];
  enabled?: boolean;
  capture?: boolean;
  target?: "window" | "document";
}) {
  useGlobalKeydown(
    () => {
      seen.push(value);
    },
    { enabled, capture, target },
  );
  return null;
}

function press(target: Window | Document = window) {
  act(() => {
    target.dispatchEvent(new KeyboardEvent("keydown", { key: "o", metaKey: true }));
  });
}

it("adds one listener across renders and calls the newest handler", () => {
  const add = vi.spyOn(window, "addEventListener");
  const remove = vi.spyOn(window, "removeEventListener");
  const seen: number[] = [];
  for (const value of [1, 2, 3]) {
    act(() => {
      root.render(<Probe value={value} seen={seen} />);
    });
  }
  expect(keydownCalls(add)).toHaveLength(1);
  expect(keydownCalls(remove)).toHaveLength(0);
  press();
  expect(seen).toEqual([3]);
});
