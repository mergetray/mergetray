// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { StreamPreview } from "../bindings/StreamPreview";
import { BuildPreviewTab } from "./BuildPreviewTab";

const origin = "http://localhost:5173";
const mutate = vi.hoisted(() => vi.fn());
let preview: StreamPreview | undefined = {
  state: "running",
  terminalId: "preview",
  url: `${origin}/`,
};
vi.mock("../api/queries", () => ({
  useStreamPreview: () => ({
    data: preview,
  }),
  useDispatch: () => ({ mutate, isPending: false, isError: false }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
  mutate.mockClear();
  preview = { state: "running", terminalId: "preview", url: `${origin}/` };
});

it("tracks frame navigation and reloads the current page without remounting it", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.spyOn(HTMLIFrameElement.prototype, "contentWindow", "get").mockReturnValue(window);
  const stream = (await mockBackend.listStreams())[0];
  if (!stream) throw new Error("Expected a preview stream");
  const detail = await mockBackend.streamDetail(stream.stream.id);
  const host = document.createElement("div");
  const root = createRoot(host);
  try {
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    const frame = host.querySelector("iframe");
    const address = host.querySelector("input");
    const form = host.querySelector("form");
    if (!frame?.contentWindow || !address || !form) throw new Error("Expected preview controls");
    const post = vi.spyOn(frame.contentWindow, "postMessage").mockImplementation(() => undefined);
    const navigate = (source: Window | null, from: string, url: string) => {
      act(() => {
        window.dispatchEvent(
          new MessageEvent("message", {
            source,
            origin: from,
            data: { type: "mergetray-preview-location", url },
          }),
        );
      });
    };
    navigate(null, origin, `${origin}/wrong-frame`);
    navigate(frame.contentWindow, "http://localhost:9999", `${origin}/wrong-origin`);
    navigate(frame.contentWindow, origin, "https://example.com/");
    expect(address.value).toBe(`${origin}/`);

    navigate(frame.contentWindow, origin, `${origin}/nested`);
    expect(address.value).toBe(`${origin}/nested`);
    act(() => {
      form.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(post).toHaveBeenCalledWith({ type: "mergetray-preview-reload" }, origin);
    expect(host.querySelector("iframe")).toBe(frame);

    navigate(frame.contentWindow, origin, `${origin}/`);
    expect(address.value).toBe(`${origin}/`);
    const stop = [...host.querySelectorAll("button")].find(
      (b) => b.getAttribute("aria-label") === "Teardown",
    );
    if (!stop) throw new Error("Expected Teardown");
    act(() => {
      stop.click();
    });
    expect(mutate).toHaveBeenCalledWith({
      type: "stop_preview",
      teardownCommand: null,
      streamId: detail.summary.stream.id,
    });
    preview = { state: "stopped", terminalId: null };
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    expect(host.querySelector("iframe")).toBeNull();
    // Empty state already renders "Start the preview"; avoid a duplicate toolbar Start play button.
    const toolbarStart = [...host.querySelectorAll("button")].find(
      (b) => b.getAttribute("aria-label") === "Start",
    );
    expect(toolbarStart).toBeUndefined();
    const emptyStart = [...host.querySelectorAll("button")].find((b) =>
      b.textContent.includes("Start the preview"),
    );
    expect(emptyStart).toBeDefined();

    // Setting up also renders a centered spinner button; don't duplicate Start in the toolbar.
    preview = {
      state: "setting_up",
      streamId: detail.summary.stream.id,
      sessionId: "setup-session",
    };
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    expect(
      [...host.querySelectorAll("button")].find((b) => b.getAttribute("aria-label") === "Start"),
    ).toBeUndefined();
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});
