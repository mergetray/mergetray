import { describe, expect, it } from "vitest";

import { openedView } from "./openTarget";

const stream = "01a2a652-980a-7043-bce8-46d85e0ea342";
const workflow = "01a2a652-980a-7043-bce8-46d85e0ea343";
const session = "01a2a652-980a-7043-bce8-46d85e0ea344";

describe("openedView", () => {
  it("opens a stream at a tab or session", () => {
    expect(openedView({ kind: "stream", streamId: stream, tab: null, sessionId: null })).toEqual({
      kind: "stream",
      id: stream,
      tab: null,
      sessionId: null,
    });
    expect(
      openedView({ kind: "stream", streamId: stream, tab: "pull-request", sessionId: null }),
    ).toEqual({ kind: "stream", id: stream, tab: "pull-request", sessionId: null });
    expect(
      openedView({ kind: "stream", streamId: stream, tab: "sessions", sessionId: session }),
    ).toEqual({ kind: "stream", id: stream, tab: "sessions", sessionId: session });
  });

  it("opens a stream's Code at a file", () => {
    expect(
      openedView({
        kind: "stream",
        streamId: stream,
        tab: "code",
        sessionId: null,
        file: "src/app/page.tsx",
      }),
    ).toEqual({
      kind: "stream",
      id: stream,
      tab: "code",
      sessionId: null,
      file: "src/app/page.tsx",
    });
  });

  it("names Overview lists as Home does", () => {
    expect(openedView({ kind: "overview", mode: null })).toEqual({ kind: "home" });
    expect(openedView({ kind: "overview", mode: "inbox" })).toEqual({ kind: "home" });
    expect(openedView({ kind: "overview", mode: "pull-requests" })).toEqual({
      kind: "home",
      mode: "pr",
    });
    expect(openedView({ kind: "overview", mode: "snoozed" })).toEqual({
      kind: "home",
      mode: "snoozed",
    });
  });

  it("opens Metrics, Automations tabs, and workflows", () => {
    expect(openedView({ kind: "metrics" })).toEqual({ kind: "metrics" });
    expect(openedView({ kind: "automations", tab: null })).toEqual({ kind: "automations" });
    expect(openedView({ kind: "automations", tab: "routines" })).toEqual({
      kind: "automations",
      tab: "routines",
    });
    expect(openedView({ kind: "automations", tab: "triggers" })).toEqual({
      kind: "automations",
      tab: "nodes",
    });
    expect(openedView({ kind: "workflow", workflowId: workflow })).toEqual({
      kind: "workflow",
      id: workflow,
    });
  });

  it("keeps old Settings links where they moved", () => {
    expect(openedView({ kind: "settings", section: null })).toEqual({
      kind: "settings",
      tab: "general",
    });
    expect(openedView({ kind: "settings", section: "agents" })).toEqual({
      kind: "settings",
      tab: "agents",
    });
    expect(openedView({ kind: "settings", section: "triggers" })).toEqual({
      kind: "automations",
      tab: "nodes",
    });
    expect(openedView({ kind: "settings", section: "completed" })).toEqual({
      kind: "home",
      mode: "done",
    });
  });
});
