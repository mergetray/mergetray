// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { PREVIEW_FADE } from "../lib/previewBounds";
import { Modal } from "./Modal";

afterEach(() => {
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

it("marks its backdrop for the Design view to fade under", () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <Modal open title="Create pull request" onClose={() => undefined}>
        Body
      </Modal>,
    );
  });
  const marked = document.querySelectorAll(`[${PREVIEW_FADE}]`);
  expect(marked).toHaveLength(1);
  expect(marked[0]?.className).toContain("inset-0");
  act(() => {
    root.unmount();
  });
});
