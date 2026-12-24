// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import { useDispatch } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { repositoryLabel } from "../lib/repository";
import { FirstSessionRepository } from "./FirstSessionRepository";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  // happy-dom has no top layer for the picker's menu.
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});
afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const settle = async (ms = 300) => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
};

function Picker({ detail, launching }: { detail: StreamDetail; launching?: boolean }) {
  const dispatch = useDispatch();
  return (
    <FirstSessionRepository
      detail={detail}
      dispatch={dispatch}
      {...(launching === undefined ? {} : { launching })}
    />
  );
}

/** The repository's name, as the heading shows it. */
const nameOf = (label: string) => label.split("/").at(-1) ?? label;

function render(detail: StreamDetail, launching?: boolean) {
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Picker detail={detail} {...(launching === undefined ? {} : { launching })} />
      </QueryClientProvider>,
    );
  });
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

it("lets a person pick the repository before the first session, which brings its default workflow", async () => {
  await mockBackend.dispatch({ type: "register_repository", path: "/tmp/first-session-other" });
  const repositories = await mockBackend.listRepositories();
  const [first] = repositories;
  const second = repositories.at(-1);
  if (!first || !second || first === second) throw new Error("Expected two repositories");
  const probe = await mockBackend.streamDetail((await newStream(first.repository.id)).id);
  const semi = probe.attachedWorkflow.choices.find((choice) => choice.name === "Semi-automatic");
  if (!semi) throw new Error("Expected the Semi-automatic workflow");
  await mockBackend.dispatch({
    type: "set_repository_workflow",
    repositoryId: second.repository.id,
    workflowId: semi.workflowId,
    kind: "own_streams",
  });
  const stream = await newStream(first.repository.id);
  const view = render(await mockBackend.streamDetail(stream.id));
  try {
    await settle();
    const heading = view.host.querySelector("h2");
    expect(heading?.textContent).toBe(
      // A new stream is an Issue, so the heading asks what to plan.
      `What should we plan in ${nameOf(repositoryLabel(first.repository))}?`,
    );
    const button = view.host.querySelector<HTMLButtonElement>("h2 button");
    if (!button) throw new Error("Expected the repository picker in the heading");

    act(() => {
      button.click();
    });
    await settle(50);
    const search = document.querySelector<HTMLInputElement>(
      "input[aria-label='Search repositories']",
    );
    if (!search) throw new Error("Expected the search field");
    const rows = () => [...document.querySelectorAll<HTMLElement>("[role='option']")];
    expect(rows().length).toBe(2);
    expect(search.getAttribute("aria-controls")).toBe(document.querySelector("[role=listbox]")?.id);
    act(() => {
      search.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    const highlighted = document.getElementById(search.getAttribute("aria-activedescendant") ?? "");
    expect(highlighted?.getAttribute("aria-selected")).toBe("false");
    // Typing narrows the list; Enter picks the highlighted repository.
    const term = nameOf(repositoryLabel(second.repository));
    act(() => {
      // The prototype's setter, past React's own, so React sees a change.
      Reflect.set(HTMLInputElement.prototype, "value", term, search);
      search.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle(50);
    expect(rows().map((row) => row.textContent)).toEqual([expect.stringContaining(term)]);
    act(() => {
      search.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    await settle();

    const moved = await mockBackend.streamDetail(stream.id);
    expect(moved.summary.stream.repositoryId).toBe(second.repository.id);
    expect(moved.attachedWorkflow.run?.definition.name).toBe("Semi-automatic");

    // Moving to No repository clears the untouched default so picking the first
    // repository again restores its default workflow.
    await mockBackend.dispatch({
      type: "move_stream",
      streamId: stream.id,
      repositoryId: null,
    });
    const cleared = await mockBackend.streamDetail(stream.id);
    expect(cleared.summary.stream.repositoryId).toBeNull();
    expect(cleared.attachedWorkflow.run?.state).toBe("replaced");

    await mockBackend.dispatch({
      type: "move_stream",
      streamId: stream.id,
      repositoryId: first.repository.id,
    });
    const restored = await mockBackend.streamDetail(stream.id);
    expect(restored.summary.stream.repositoryId).toBe(first.repository.id);
    expect(restored.attachedWorkflow.run?.state).not.toBe("replaced");
    expect(restored.attachedWorkflow.run?.definition.name).toBe("Manual");
  } finally {
    view.close();
  }
});

it("can be held still while the first session launches", async () => {
  const [summary] = await mockBackend.listStreams();
  if (!summary) throw new Error("Expected a preview stream");
  await mockBackend.dispatch({
    type: "start_session",
    streamId: summary.stream.id,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: "reply hello",
    files: [],
    model: null,
    effort: null,
  });
  const stream = await newStream(summary.stream.repositoryId ?? "");
  const view = render(await mockBackend.streamDetail(stream.id), true);
  try {
    await settle();
    const button = view.host.querySelector<HTMLButtonElement>("h2 button");
    expect(button).not.toBeNull();
    expect(button?.disabled).toBe(true);
  } finally {
    view.close();
  }
});

it("isn't offered once the stream has sessions", async () => {
  const [summary] = await mockBackend.listStreams();
  if (!summary) throw new Error("Expected a preview stream");
  await mockBackend.dispatch({
    type: "start_session",
    streamId: summary.stream.id,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: "reply hello",
    files: [],
    model: null,
    effort: null,
  });
  const view = render(await mockBackend.streamDetail(summary.stream.id));
  try {
    await settle();
    expect(view.host.querySelector("h2")).toBeNull();
  } finally {
    view.close();
  }
});

it("offers working without a repository", async () => {
  const [first] = await mockBackend.listRepositories();
  if (!first) throw new Error("Expected a repository");
  const stream = await newStream(first.repository.id);
  const view = render(await mockBackend.streamDetail(stream.id));
  try {
    await settle();
    act(() => {
      view.host.querySelector<HTMLButtonElement>("h2 button")?.click();
    });
    await settle(50);
    const none = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
      (item) => item.textContent === "Don’t use a repository",
    );
    if (!none) throw new Error("Expected the way out of a repository");
    act(() => {
      none.click();
    });
    await settle();
    expect((await mockBackend.streamDetail(stream.id)).summary.stream.repositoryId).toBeNull();
  } finally {
    view.close();
  }
});

async function newStream(repositoryId: string) {
  const outcome = await mockBackend.dispatch({
    type: "create_stream",
    title: "Pick a repository",
    intent: "",
    repositoryId,
    parentId: null,
    source: null,
    localCheckout: false,
  });
  if (outcome.type !== "stream_created") throw new Error("Expected a stream");
  return outcome.stream;
}
