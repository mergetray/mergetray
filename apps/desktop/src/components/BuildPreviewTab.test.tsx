// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { Approval } from "../bindings/Approval";
import type { ServerState } from "../bindings/ServerState";
import type { SessionDetail } from "../bindings/SessionDetail";
import type { StreamPreviews } from "../bindings/StreamPreviews";
import { openDialog } from "../lib/keyboardTargets";
import { PanelVisible } from "../lib/panelVisibility";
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
  target: { kind: "url", url: `${origin}/` },
});
let setupSession: SessionDetail | undefined;
let streamDeviceId: string | undefined;
const useStreamPreviewsMock = vi.hoisted(() => vi.fn());
vi.mock("../api/queries", () => ({
  useStreamPreviews: (...args: unknown[]) => {
    useStreamPreviewsMock(...args);
    return { data: preview };
  },
  useStreamDeviceContext: () => streamDeviceId,
  useDispatch: () => ({ mutate, isPending: false, isError: false }),
  useSessionDetail: () => ({ data: setupSession }),
}));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  localStorage.clear();
  mutate.mockClear();
  useStreamPreviewsMock.mockClear();
  streamDeviceId = undefined;
  preview = previews({
    state: "running",
    terminalId: "preview",
    target: { kind: "url", url: `${origin}/` },
  });
  setupSession = undefined;
});

it("asks to save the servers the setup agent found in a dialog", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const stream = (await mockBackend.listStreams())[0];
  if (!stream) throw new Error("Expected a preview stream");
  const detail = await mockBackend.streamDetail(stream.stream.id);
  const session = (
    await Promise.all(
      (await mockBackend.listStreams()).map((each) => mockBackend.streamDetail(each.stream.id)),
    )
  ).flatMap((each) => each.sessions)[0];
  if (!session) throw new Error("Expected a session");
  const base = await mockBackend.sessionDetail(session.session.id);
  const approvalId = crypto.randomUUID();
  setupSession = {
    ...base,
    approvals: [
      {
        id: approvalId,
        sessionId: session.session.id,
        turnId: "turn",
        kind: "workflow_change",
        status: "pending",
        decision: null,
        request: {
          itemId: "preview-setup",
          command: 'Web app:\nexec pnpm dev --port "$PORT"',
          cwd: null,
          reason: "Save the preview server for acme/web?",
          permissions: null,
          configuration: {
            repository: "acme/web",
            servers: [
              { name: "Web app", command: 'exec pnpm dev --port "$PORT"', teardownCommand: "" },
            ],
            previousServers: [],
          },
          path: null,
          copiedPath: null,
          questions: [],
        },
        createdAt: 0,
        resolvedAt: null,
      },
    ],
  };
  preview = previews(
    { state: "stopped", terminalId: null },
    { state: "setting_up", streamId: stream.stream.id, sessionId: session.session.id },
  );
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const dialog = openDialog;
  const button = (scope: ParentNode, name: string) =>
    [...scope.querySelectorAll("button")].find(
      (each) => each.textContent === name || each.getAttribute("aria-label") === name,
    );
  const render = (visible: boolean) => {
    act(() => {
      root.render(
        <PanelVisible.Provider value={visible}>
          <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />
        </PanelVisible.Provider>,
      );
    });
  };
  try {
    // Behind another tab, it waits rather than opening over that tab.
    render(false);
    expect(dialog()).toBeNull();
    expect(button(host, "Review")).toBeDefined();
    render(true);
    const open = dialog();
    if (!open) throw new Error("Expected the dialog");
    expect(open.textContent).toContain("Save the preview server");
    expect(open.textContent).toContain("acme/web");
    expect(open.textContent).toContain("Web app");
    // The command is highlighted as shell.
    expect(open.querySelector(".preview-setup-command .hljs-string")).not.toBeNull();
    expect(open.querySelector(".preview-setup-command")?.textContent).toBe(
      'exec pnpm dev --port "$PORT"',
    );
    // No inline card behind it.
    expect(host.querySelector(".preview-approvals .approval")).toBeNull();

    // Closing it leaves a way back.
    act(() => {
      button(open, "Close")?.click();
    });
    expect(dialog()).toBeNull();
    const review = button(host, "Review");
    if (!review) throw new Error("Expected a way back to the dialog");
    act(() => {
      review.click();
    });
    const reopened = dialog();
    if (!reopened) throw new Error("Expected the dialog again");

    act(() => {
      button(reopened, "Save server")?.click();
    });
    expect(mutate).toHaveBeenCalledWith({
      type: "resolve_approval",
      approvalId,
      decision: "accept",
    });
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});

it("shows the setup agent's pending approval while the preview is being set up", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const stream = (await mockBackend.listStreams())[0];
  if (!stream) throw new Error("Expected a preview stream");
  const detail = await mockBackend.streamDetail(stream.stream.id);
  const session = (
    await Promise.all(
      (await mockBackend.listStreams()).map((each) => mockBackend.streamDetail(each.stream.id)),
    )
  ).flatMap((each) => each.sessions)[0];
  if (!session) throw new Error("Expected a session");
  const base = await mockBackend.sessionDetail(session.session.id);
  const approval = (reason: string, status: Approval["status"]): Approval => ({
    id: crypto.randomUUID(),
    sessionId: session.session.id,
    turnId: "turn",
    kind: "workflow_change",
    status,
    decision: status === "pending" ? null : "accept",
    request: {
      itemId: "preview-setup",
      command: "pnpm dev",
      cwd: null,
      reason,
      permissions: null,
      configuration: null,
      path: null,
      copiedPath: null,
      questions: [],
    },
    createdAt: 0,
    resolvedAt: status === "pending" ? null : 1,
  });
  setupSession = {
    ...base,
    approvals: [
      approval("Save preview command for app?", "pending"),
      approval("Mark preview unavailable for app?", "accepted"),
    ],
  };
  preview = previews(
    { state: "stopped", terminalId: null },
    { state: "setting_up", streamId: stream.stream.id, sessionId: session.session.id },
  );
  const host = document.createElement("div");
  const root = createRoot(host);
  const render = () => {
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
  };
  const cards = () =>
    [...host.querySelectorAll(".preview-approvals .approval strong")].map((c) => c.textContent);
  try {
    render();
    expect(cards()).toEqual(["Save preview command for app?"]);

    // Nothing pending: no empty box taking up the tab's gap.
    setupSession = { ...setupSession, approvals: setupSession.approvals.slice(1) };
    render();
    expect(host.querySelector(".preview-approvals")).toBeNull();

    // Once setup is over, the cards go even if the session still has one.
    setupSession = {
      ...setupSession,
      approvals: [approval("Save preview command for app?", "pending")],
    };
    preview = previews({ state: "stopped", terminalId: null });
    render();
    expect(host.querySelector(".preview-approvals")).toBeNull();
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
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

it("marks the browser frame loaded once its page loads, and not before", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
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
    if (!frame) throw new Error("Expected the preview frame");
    // Until then, styles.css shows the app's surface behind it, not white.
    expect(frame.dataset["loaded"]).toBeUndefined();
    act(() => {
      frame.dispatchEvent(new Event("load"));
    });
    expect(frame.dataset["loaded"]).toBe("true");
  } finally {
    act(() => {
      root.unmount();
    });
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

    // Coming back, it opens on the page it was left on, looking the way it was left.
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
    expect(location).toBe(canvasAddress(4821, `${origin}/team`, look, stream.stream.id));
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
    vi.useRealTimers();
  }
});

it("explains that localhost web and iOS Simulator previews are unavailable on remote streams", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  streamDeviceId = "dev-studio";
  const view = {
    open: vi.fn(() => Promise.resolve()),
    place: vi.fn(() => Promise.resolve()),
    veil: vi.fn(() => Promise.resolve()),
    go: vi.fn(() => Promise.resolve()),
    url: () => Promise.resolve(null),
    close: vi.fn(() => Promise.resolve()),
    canvasPort: () => Promise.resolve(4821),
    onCursor: vi.fn(() => Promise.resolve(() => undefined)),
  };
  vi.spyOn(backend, "previewView", "get").mockReturnValue(view);
  const attachSim = vi.spyOn(backend, "attachSimulator");
  const simDevice = vi.spyOn(backend, "simulatorDevice");
  const stream = (await mockBackend.listStreams())[0];
  if (!stream) throw new Error("Expected a preview stream");
  const base = await mockBackend.streamDetail(stream.stream.id);
  const detail = {
    ...base,
    summary: { ...base.summary, deviceId: "dev-studio", deviceName: "Mac Studio" },
  };
  const host = document.createElement("div");
  const root = createRoot(host);
  try {
    act(() => {
      root.render(
        <BuildPreviewTab detail={detail} onShowOutput={vi.fn()} onOpenSession={vi.fn()} />,
      );
    });
    expect(host.textContent).toContain("Previews aren’t available for remote streams yet");
    expect(host.textContent).toContain("localhost");
    expect(host.textContent).toContain("iOS Simulator");
    expect(host.textContent).toContain("Mac Studio");
    expect(host.querySelector("iframe")).toBeNull();
    expect(host.querySelector("input")).toBeNull();
    expect(useStreamPreviewsMock).not.toHaveBeenCalled();
    expect(view.open).not.toHaveBeenCalled();
    expect(attachSim).not.toHaveBeenCalled();
    expect(simDevice).not.toHaveBeenCalled();
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});
