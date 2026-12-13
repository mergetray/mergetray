// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { actionFeedback } from "../api/actionFeedback";
import { mockBackend } from "../api/mock";
import type { Action } from "../bindings/Action";
import type { StreamSummary } from "../bindings/StreamSummary";
import { ActionFeedback } from "./ActionFeedback";

let root: ReturnType<typeof createRoot> | undefined;
let host: HTMLDivElement | undefined;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  if (root) {
    act(() => {
      root?.unmount();
    });
    root = undefined;
  }
  host?.remove();
  host = undefined;
  for (const entry of actionFeedback.snapshot()) actionFeedback.dismiss(entry.id);
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

function mountFeedback(streams: readonly StreamSummary[]) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() => {
    root?.render(<ActionFeedback streams={streams} />);
  });
  return host;
}

it("renders calm human copy on completion without robotic Done suffixes", async () => {
  const streams = await mockBackend.listStreams();
  const sample = streams[0];
  if (!sample) throw new Error("Expected a preview stream");
  const container = mountFeedback(streams);

  act(() => {
    const entry = actionFeedback.start({
      type: "set_attention",
      streamId: sample.stream.id,
      change: { state: "done" },
    });
    actionFeedback.finish(entry, null);
  });

  expect(container.textContent).toContain("Stream archived");
  expect(container.textContent).toContain(sample.stream.title);
  expect(container.textContent).not.toContain("· Done");
  expect(container.textContent).not.toContain("Mark stream done");
});

it("keeps instant visual actions quiet on success but still surfaces errors", async () => {
  const streams = await mockBackend.listStreams();
  const sample = streams[0];
  if (!sample) throw new Error("Expected a preview stream");
  const container = mountFeedback(streams);

  const quietActions: readonly Action[] = [
    { type: "open_terminal", streamId: sample.stream.id, rows: 24, cols: 80 },
    { type: "set_note", streamId: sample.stream.id, text: "Check Monday" },
    {
      type: "edit_context",
      streamId: sample.stream.id,
      baseRevision: 0,
      markdown: "Updated",
      reason: "",
    },
    { type: "stage_files", streamId: sample.stream.id, paths: ["a.ts"] },
  ];

  act(() => {
    for (const action of quietActions) {
      const entry = actionFeedback.start(action);
      actionFeedback.finish(entry, null);
    }
  });

  expect(container.querySelector('[role="status"]')).toBeNull();

  act(() => {
    const failed = actionFeedback.start({
      type: "open_terminal",
      streamId: sample.stream.id,
      rows: 24,
      cols: 80,
    });
    actionFeedback.finish(failed, new Error("Shell failed to start"));
  });

  expect(container.textContent).toContain("Open terminal failed");
  expect(container.textContent).toContain("Shell failed to start");
});

it("renders an Undo button on undoable feedback with a longer auto-dismiss window", async () => {
  const streams = await mockBackend.listStreams();
  const sample = streams[0];
  if (!sample) throw new Error("Expected a preview stream");
  vi.useFakeTimers();
  const container = mountFeedback(streams);
  const onUndo = vi.fn();

  act(() => {
    const entry = actionFeedback.start("Archive stream", {
      done: "Stream archived",
      streamId: sample.stream.id,
      action: { label: "Undo", onAction: onUndo },
    });
    actionFeedback.finish(entry, null);
  });

  // Still visible past the standard 3s window so the user has time to undo.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });

  const undo = [...container.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Undo",
  );
  if (!undo) throw new Error("Expected Undo button on archive toast");

  act(() => {
    undo.click();
  });

  expect(onUndo).toHaveBeenCalledTimes(1);
  expect(container.querySelector('[role="status"]')).toBeNull();
});
