// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { ServerState } from "../bindings/ServerState";
import type { StreamPreviews } from "../bindings/StreamPreviews";
import { canvasAddress } from "../lib/previewCanvas";
import { BuildPreviewTab } from "./BuildPreviewTab";

const origin = "http://localhost:5173";
const mutate = vi.hoisted(() => vi.fn());
const server = {
  id: "server",
  name: "Web app",
  command: "pnpm dev",
  teardownCommand: "",
  url: "",
};
const previews = (
  state: ServerState,
  setup: StreamPreviews["setup"] = { state: "ready", rediscovering: null },
): StreamPreviews => ({ setup, servers: [{ server, archived: false, state }] });
let preview: StreamPreviews | undefined = previews({
  state: "running",
  terminalId: "preview",
  url: `${origin}/`,
});
vi.mock("../api/queries", () => ({
  useStreamPreviews: () => ({
    data: preview,
  }),
  useDispatch: () => ({ mutate, isPending: false, isError: false }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
  mutate.mockClear();
  preview = previews({ state: "running", terminalId: "preview", url: `${origin}/` });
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
    const power = () => host.querySelector<HTMLButtonElement>(".preview-power");
    const says = () => power()?.querySelector('[aria-hidden="false"]')?.textContent;
    const stop = power();
    if (!stop) throw new Error("Expected Shutdown");
    expect(says()).toBe("Shutdown");
    act(() => {
      stop.click();
    });
    expect(mutate).toHaveBeenCalledWith({
      type: "stop_preview",
      serverId: "server",
      teardownCommand: null,
      streamId: detail.summary.stream.id,
    });
    preview = previews({ state: "stopped", terminalId: null });
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    expect(host.querySelector("iframe")).toBeNull();
    // The same button, so it can change its size from one to the other.
    expect(power()).toBe(stop);
    expect(says()).toBe("Start");
    expect(stop.disabled).toBe(false);
    // The servers are listed, each with its own Start.
    expect(host.querySelector(".server-list")?.textContent).toContain("pnpm dev");
    const rowStart = [...host.querySelectorAll<HTMLButtonElement>(".server-list button")].find(
      (b) => b.textContent === "Start",
    );
    act(() => {
      rowStart?.click();
    });
    expect(mutate).toHaveBeenLastCalledWith({
      type: "start_preview",
      serverId: "server",
      streamId: detail.summary.stream.id,
      rows: 24,
      cols: 100,
    });

    // While an agent works the servers out again, the saved ones still start.
    const openSession = vi.fn();
    preview = previews(
      { state: "stopped", terminalId: null },
      {
        state: "ready",
        rediscovering: { streamId: detail.summary.stream.id, sessionId: "setup-session" },
      },
    );
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={openSession} />,
      );
    });
    expect(says()).toBe("Start");
    expect(power()?.disabled).toBe(false);
    expect(host.querySelector(".server-list")).not.toBeNull();
    const showSession = [...host.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent === "Show session",
    );
    act(() => {
      showSession?.click();
    });
    expect(openSession).toHaveBeenCalledWith("setup-session");
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});

it("always shows the page on the canvas", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  let location = `${origin}/`;
  let showCursor: (cursor: string) => void = () => undefined;
  const view = {
    open: vi.fn((url: string) => {
      location = url;
      return Promise.resolve();
    }),
    place: vi.fn(() => Promise.resolve()),
    veil: vi.fn(() => Promise.resolve()),
    go: vi.fn(() => Promise.resolve()),
    url: () => Promise.resolve(location),
    close: vi.fn(() => Promise.resolve()),
    canvasPort: () => Promise.resolve(4821),
    onCursor: vi.fn((listener: (cursor: string) => void) => {
      showCursor = listener;
      return Promise.resolve(() => undefined);
    }),
  };
  vi.spyOn(backend, "previewView", "get").mockReturnValue(view);
  const stream = (await mockBackend.listStreams())[0];
  if (!stream) throw new Error("Expected a preview stream");
  const detail = await mockBackend.streamDetail(stream.stream.id);
  vi.useFakeTimers();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const settle = () => act(() => vi.advanceTimersByTimeAsync(600));
  try {
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    await settle();
    expect(view.open).toHaveBeenCalledTimes(1);
    expect(location).toBe(canvasAddress(4821, `${origin}/`, "", stream.stream.id));
    expect(host.querySelector("input")?.value).toBe(`${origin}/`);
    // There's no other way to show it.
    expect([...host.querySelectorAll("button")].map((each) => each.textContent)).not.toContain(
      "Design",
    );
    // The interface beneath it shows the same pointer, so the two don't fight over it.
    act(() => {
      showCursor("zoom-in");
    });
    expect(host.querySelector<HTMLElement>(".design-frame")?.style.cursor).toBe("zoom-in");

    // The canvas has the sizes in its own bar. Using them opens nothing here.
    expect(host.querySelector('[aria-label="Device"]')).toBeNull();
    const opened = view.open.mock.calls.length;
    const look = "viewport=mobile&full=1&at=0.5%2C200%2C900";
    location = canvasAddress(4821, `${origin}/team`, look, stream.stream.id);
    await settle();
    expect(host.querySelector("input")?.value).toBe(`${origin}/team`);
    expect(view.open).toHaveBeenCalledTimes(opened);

    // Coming back, it looks the way it was left.
    act(() => {
      root.render(null);
    });
    await settle();
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    await settle();
    expect(view.open).toHaveBeenCalledTimes(opened + 1);
    expect(location).toBe(canvasAddress(4821, `${origin}/`, look, stream.stream.id));
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
    vi.useRealTimers();
  }
});
