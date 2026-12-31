// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { Session } from "../bindings/Session";
import { rememberTab } from "../lib/streamTabs";
import { closePanelWindows } from "./StreamToolDock";
import { StreamView } from "./StreamView";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("CSS", { ...globalThis.CSS, highlights: new Map() });
  // happy-dom has no top layer for the picker's menu.
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});
afterEach(() => {
  closePanelWindows();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const settle = async (ms = 300) => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
};

/** Starts a session that works until it's interrupted. */
async function startHanging(streamId: string, title: string): Promise<Session> {
  const outcome = await mockBackend.dispatch({
    type: "start_session",
    streamId,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: `hang ${title}`,
    files: [],
    model: null,
    effort: null,
  });
  if (outcome.type !== "session_started") throw new Error("Expected a session");
  // Sessions keep the order they started in; keep each start in its own millisecond.
  await new Promise((resolve) => setTimeout(resolve, 5));
  return outcome.session;
}

/** Starts a session that has stopped working, so it can be ended. */
async function startStopped(streamId: string, title: string): Promise<Session> {
  const session = await startHanging(streamId, title);
  await mockBackend.dispatch({ type: "interrupt_session", sessionId: session.id });
  return session;
}

async function openAt(streamId: string, session: Session) {
  rememberTab(streamId, "context");
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamView
          chrome={null}
          streamId={streamId}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onOpenWorkflow={() => undefined}
          onOpenWorkflowRun={() => undefined}
          onMaximizePreview={() => undefined}
          onDismiss={() => undefined}
          destination={{
            type: "session_output",
            sessionId: session.id,
            turnId: session.currentTurnId ?? "",
          }}
        />
      </QueryClientProvider>,
    );
  });
  await settle();
  return {
    host,
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
    },
  };
}

it("ends sessions from their rows in the menu, by pointer or by key", async () => {
  const [summary] = await mockBackend.listStreams();
  if (!summary) throw new Error("Expected a preview stream");
  const id = summary.stream.id;
  const first = await startStopped(id, "Row end first");
  const shown = await startStopped(id, "Row end shown");
  const other = await startStopped(id, "Row end other");
  const working = await startHanging(id, "Row end working");

  const stream = await openAt(id, shown);
  try {
    const picker = stream.host.querySelector(".sessions-head .session-picker");
    const shownTitle = () => picker?.querySelector(".session-picker-title")?.textContent;
    expect(shownTitle()).toBe(shown.title);

    const button = picker?.querySelector<HTMLButtonElement>(".session-picker-button");
    if (!button) throw new Error("Expected the session picker");
    act(() => {
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await settle(50);
    const menu = document.querySelector<HTMLElement>(".session-picker-menu");
    if (!menu) throw new Error("Expected the picker's menu");

    // New session comes first, above the sessions.
    const [command, separator, group] = [...menu.children];
    expect(command?.textContent).toBe("New session");
    expect(separator?.getAttribute("role")).toBe("separator");
    expect(group?.classList).toContain("session-picker-group");

    const row = (session: Session) => {
      const found = [...menu.querySelectorAll<HTMLElement>("[role='option']")].find(
        (option) =>
          option.querySelector(".session-picker-option-title")?.textContent === session.title,
      );
      if (!found) throw new Error(`No row for ${session.title}`);
      return found;
    };
    const groupOf = (session: Session) => {
      let heading: string | null = null;
      for (const child of menu.children) {
        if (child.classList.contains("session-picker-group")) heading = child.textContent;
        if (child === row(session)) return heading;
      }
      return null;
    };
    const endButton = (session: Session) =>
      row(session).querySelector<HTMLButtonElement>(".session-picker-end");

    // Only open sessions that have stopped working can be ended.
    expect(endButton(first)).not.toBeNull();
    expect(endButton(shown)).not.toBeNull();
    expect(endButton(working)).toBeNull();
    expect(row(working).hasAttribute("aria-keyshortcuts")).toBe(false);
    expect(endButton(shown)?.getAttribute("aria-hidden")).toBe("true");
    expect(endButton(shown)?.tabIndex).toBe(-1);

    // Ending a session that isn't on screen leaves the one on screen.
    act(() => {
      endButton(other)?.click();
    });
    await settle();
    expect(shownTitle()).toBe(shown.title);
    expect(groupOf(other)).toBe("Ended");
    expect(endButton(other)).toBeNull();
    expect(document.querySelector(".session-picker-menu")).toBe(menu);

    // ⌫ ends the focused row. Ending the one on screen moves to the next open one.
    act(() => {
      row(shown).dispatchEvent(
        new PointerEvent("pointermove", { bubbles: true, screenX: 10, screenY: 10 }),
      );
    });
    expect(row(shown).hasAttribute("data-focus")).toBe(true);
    act(() => {
      menu.dispatchEvent(new KeyboardEvent("keydown", { key: "Backspace", bubbles: true }));
    });
    await settle();
    expect(shownTitle()).toBe(working.title);
    expect(groupOf(shown)).toBe("Ended");
    const detail = await mockBackend.streamDetail(id);
    const ended = (session: Session) =>
      detail.sessions.find((item) => item.session.id === session.id)?.session.endedAt ?? null;
    expect(ended(other)).not.toBeNull();
    expect(ended(shown)).not.toBeNull();
    expect(ended(first)).toBeNull();
  } finally {
    stream.close();
    await mockBackend.dispatch({ type: "interrupt_session", sessionId: working.id });
  }
});

it("shows a spinner for a working session in the switcher, and a dot otherwise", async () => {
  const [summary] = await mockBackend.listStreams();
  if (!summary) throw new Error("Expected a preview stream");
  const id = summary.stream.id;
  const stopped = await startStopped(id, "Spinner stopped");
  const working = await startHanging(id, "Spinner working");

  const stream = await openAt(id, working);
  try {
    const button = stream.host.querySelector<HTMLButtonElement>(
      ".sessions-head .session-picker-button",
    );
    if (!button) throw new Error("Expected the session picker");
    expect(button.querySelector('[aria-label="Working"]')).not.toBeNull();
    expect(button.querySelector(".session-picker-dot")).toBeNull();

    act(() => {
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await settle(50);
    const row = (value: string) =>
      document.querySelector(`.session-picker-option[data-picker-value="${value}"]`);
    expect(row(working.id)?.querySelector('[aria-label="Working"]')).not.toBeNull();
    expect(row(stopped.id)?.querySelector('[aria-label="Working"]')).toBeNull();
    expect(row(stopped.id)?.querySelector(".session-picker-dot")).not.toBeNull();
  } finally {
    stream.close();
    await mockBackend.dispatch({ type: "interrupt_session", sessionId: working.id });
  }
});

it("collapses the Issue and Delivery cards once the stream has context", async () => {
  // Under a parent, a stream may start untitled, as one in a repository does.
  const parent = await mockBackend.dispatch({
    type: "create_stream",
    title: "Parent",
    intent: "",
    repositoryId: null,
    parentId: null,
    source: null,
    localCheckout: false,
  });
  if (parent.type !== "stream_created") throw new Error("Expected a stream");
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "",
    intent: "",
    repositoryId: null,
    parentId: parent.stream.id,
    source: null,
    localCheckout: false,
    kind: "issue",
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  const streamId = created.stream.id;
  rememberTab(streamId, "context");
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamView
          chrome={null}
          streamId={streamId}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onOpenWorkflow={() => undefined}
          onOpenWorkflowRun={() => undefined}
          onMaximizePreview={() => undefined}
          onDismiss={() => undefined}
        />
      </QueryClientProvider>,
    );
  });
  await settle();
  const cards = () => host.querySelector(".session-start-kind-collapse");
  // An empty stream: choosing what it is comes first.
  expect(cards()?.getAttribute("data-collapsed")).toBe("false");
  expect(cards()?.hasAttribute("inert")).toBe(false);

  const edit = async (title: string | null, intent: string | null) => {
    await act(async () => {
      await mockBackend.dispatch({ type: "edit_stream", streamId, title, intent });
      await client.invalidateQueries();
    });
    await settle();
  };
  // With context, the composer just plans; Type in the context header still changes it.
  await edit(null, "Stream large files in chunks.");
  expect(cards()?.getAttribute("data-collapsed")).toBe("true");
  expect(cards()?.hasAttribute("inert")).toBe(true);
  // Clearing it brings the choice back.
  await edit(null, "");
  expect(cards()?.getAttribute("data-collapsed")).toBe("false");
  // A title is context too, and clearing it leaves the stream untitled again.
  await edit("Importer", null);
  expect(cards()?.getAttribute("data-collapsed")).toBe("true");
  await edit("", null);
  expect(cards()?.getAttribute("data-collapsed")).toBe("false");

  act(() => {
    root.unmount();
  });
  client.clear();
  host.remove();
});

it("holds the first message until a new Type has saved", async () => {
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "Type then send",
    intent: "",
    repositoryId: null,
    parentId: null,
    source: null,
    localCheckout: false,
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  const { id } = created.stream;
  // Hold the save, so the message could overtake it.
  let release: () => void = () => undefined;
  const saved = new Promise<void>((resolve) => {
    release = resolve;
  });
  const dispatch = backend.dispatch.bind(backend);
  const sent: string[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation(async (action, ...rest) => {
    sent.push(action.type);
    if (action.type === "set_stream_kind") await saved;
    return dispatch(action, ...rest);
  });

  rememberTab(id, "sessions");
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamView
          chrome={null}
          streamId={id}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onOpenWorkflow={() => undefined}
          onOpenWorkflowRun={() => undefined}
          onMaximizePreview={() => undefined}
          onDismiss={() => undefined}
        />
      </QueryClientProvider>,
    );
  });
  try {
    await settle();
    const text = host.querySelector<HTMLTextAreaElement>(".session-start-composer textarea");
    if (!text) throw new Error("Expected the composer");
    act(() => {
      Reflect.set(HTMLTextAreaElement.prototype, "value", "Build it", text);
      text.dispatchEvent(new Event("input", { bubbles: true }));
    });
    const submit = (name: string) =>
      [...host.querySelectorAll<HTMLButtonElement>(".composer-send")].find((button) =>
        button.textContent.includes(name),
      );
    expect(submit("Start planning")?.disabled).toBe(false);

    const delivery = [...host.querySelectorAll<HTMLElement>("[role=radio]")].find((radio) =>
      radio.textContent.startsWith("Delivery"),
    );
    act(() => {
      delivery?.click();
    });
    await settle(50);
    expect(sent).toContain("set_stream_kind");
    expect(submit("Start session")?.disabled).toBe(true);
    // A second pick would race the first, so Type waits too.
    const issue = [...host.querySelectorAll<HTMLElement>("[role=radio]")].find((radio) =>
      radio.textContent.startsWith("Issue"),
    );
    act(() => {
      issue?.click();
    });
    await settle(50);
    expect(sent.filter((type) => type === "set_stream_kind")).toHaveLength(1);
    act(() => {
      text.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    await settle(50);
    expect(sent).not.toContain("start_session");

    release();
    await settle();
    expect(submit("Start session")?.disabled).toBe(false);
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
