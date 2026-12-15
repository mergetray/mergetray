// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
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

function render(detail: StreamDetail, keepMounted?: boolean) {
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <FirstSessionRepository
          detail={detail}
          {...(keepMounted === undefined ? {} : { keepMounted })}
        />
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
    const button = view.host.querySelector<HTMLButtonElement>("button[aria-label='Repository']");
    if (!button) throw new Error("Expected the repository picker");
    expect(button.textContent).toContain(repositoryLabel(first.repository));

    act(() => {
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await settle(50);
    const option = [...document.querySelectorAll<HTMLElement>("[role='option']")].find(
      (item) => item.textContent === repositoryLabel(second.repository),
    );
    if (!option) throw new Error("Expected the other repository");
    act(() => {
      option.click();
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

it("stays mounted while keepMounted is true so the launch slide does not jump", async () => {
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
  const view = render(await mockBackend.streamDetail(summary.stream.id), true);
  try {
    await settle();
    const button = view.host.querySelector<HTMLButtonElement>("button[aria-label='Repository']");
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
    expect(view.host.querySelector("button[aria-label='Repository']")).toBeNull();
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
