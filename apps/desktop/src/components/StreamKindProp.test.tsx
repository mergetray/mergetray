// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import { pendingActions } from "../api/optimistic";
import { useDispatch } from "../api/queries";
import type { EnvironmentInspection } from "../bindings/EnvironmentInspection";
import type { StreamDetail } from "../bindings/StreamDetail";
import { StreamKindProp } from "./StreamKindProp";
import { useIssueUnavailable } from "./useIssueUnavailable";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});
afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

function Subject({ detail }: { detail: StreamDetail }) {
  return (
    <>
      <StreamKindProp detail={detail} dispatch={useDispatch()} />
      <output>{useIssueUnavailable(detail) ?? "available"}</output>
    </>
  );
}

async function show(detail: StreamDetail, client = new QueryClient()) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <Subject detail={detail} />
      </QueryClientProvider>,
    );
    await Promise.resolve();
  });
  return {
    button: () => host.querySelector("button"),
    unavailable: () => host.querySelector("output")?.textContent,
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
    },
  };
}

async function deliveryDetail(title: string): Promise<StreamDetail> {
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title,
    intent: "",
    repositoryId: null,
    parentId: null,
    source: null,
    localCheckout: false,
    kind: "delivery",
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  return mockBackend.streamDetail(created.stream.id);
}

it("locks Type while a change made elsewhere is saving", async () => {
  const detail = await deliveryDetail("Type elsewhere");
  const view = await show(detail);
  try {
    expect(view.button()?.disabled).toBe(false);
    const save = (streamId: string) =>
      pendingActions.add({ type: "set_stream_kind", streamId, kind: "issue" });
    let own: symbol | undefined;
    let other: symbol | undefined;
    act(() => {
      other = save("another-stream");
    });
    expect(view.button()?.disabled).toBe(false);
    act(() => {
      own = save(detail.summary.stream.id);
    });
    expect(view.button()?.disabled).toBe(true);
    act(() => {
      if (own) pendingActions.remove(own);
      if (other) pendingActions.remove(other);
    });
    expect(view.button()?.disabled).toBe(false);
  } finally {
    view.close();
  }
});

it("allows Issue while only Plan's session works, even without a workflow run", async () => {
  const created = await deliveryDetail("Plan working");
  const started = await mockBackend.dispatch({
    type: "start_session",
    streamId: created.summary.stream.id,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: "hang",
    files: [],
    model: null,
    effort: null,
  });
  if (started.type !== "session_started") throw new Error("Expected a session");
  const sessionId = started.session.id;
  const live = await mockBackend.streamDetail(created.summary.stream.id);
  const detail = (planning: boolean): StreamDetail => ({
    ...live,
    environment: null,
    attachedWorkflow: { ...live.attachedWorkflow, run: null },
    summary: {
      ...live.summary,
      status: { ...live.summary.status, completion: [{ kind: "executing", sessionId }] },
    },
    sessions: live.sessions.map((summary) => ({ ...summary, planning })),
  });
  for (const [planning, expected] of [
    [false, "Building right now"],
    [true, "available"],
  ] as const) {
    const view = await show(detail(planning));
    expect(view.unavailable()).toBe(expected);
    view.close();
  }
  await mockBackend.dispatch({ type: "interrupt_session", sessionId });
});

it("doesn't trust an earlier clean check of the worktree once checking again fails", async () => {
  const base = await deliveryDetail("Check fails later");
  let checked: EnvironmentInspection | null = null;
  for (const { stream } of await mockBackend.listStreams())
    checked ??= await mockBackend.inspectEnvironment(stream.id);
  if (checked === null) throw new Error("No stream with a worktree");
  const detail: StreamDetail = {
    ...base,
    environment: { environment: checked.environment, health: checked.health },
  };
  const inspect = vi
    .spyOn(backend, "inspectEnvironment")
    .mockResolvedValueOnce({ ...checked, changedPaths: 0, commitsAheadOfBase: 0 })
    .mockRejectedValue(new Error("git failed"));
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = await show(detail, client);
  try {
    await act(() =>
      vi.waitFor(() => {
        expect(view.unavailable()).toBe("available");
      }),
    );
    await act(async () => {
      await client.refetchQueries();
      await vi.waitFor(() => {
        expect(view.unavailable()).toBe("Couldn't check for changes");
      });
    });
  } finally {
    view.close();
    inspect.mockRestore();
  }
});
