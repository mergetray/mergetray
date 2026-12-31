// @vitest-environment happy-dom
import { expect, it } from "vitest";

import type { StreamId } from "../bindings/StreamId";
import type { StreamKind } from "../bindings/StreamKind";
import { promptText } from "../lib/pendingMessages";
import { mockBackend } from "./mock";

async function createStream(title: string, kind: StreamKind): Promise<StreamId> {
  const [widgets] = await mockBackend.listRepositories();
  if (!widgets) throw new Error("Expected a preview repository");
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title,
    intent: "",
    repositoryId: widgets.repository.id,
    parentId: null,
    source: null,
    localCheckout: false,
    kind,
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  return created.stream.id;
}

async function plan(streamId: StreamId, prompt: string, files: string[]) {
  const outcome = await mockBackend.dispatch({
    type: "start_planning",
    provider: "codex",
    streamId,
    prompt,
    files,
    model: null,
    effort: null,
  });
  if (outcome.type !== "session_started" && outcome.type !== "session_updated")
    throw new Error("Expected a session");
  return outcome.session.id;
}

async function messages(sessionId: string) {
  const { items } = await mockBackend.sessionDetail(sessionId);
  return items.flatMap(({ item }) => (item.type === "user_message" ? [item.text] : []));
}

it("makes an Issue stream Delivery when it opens a pull request", async () => {
  const id = await createStream("Ship from an issue", "issue");
  const session = await plan(id, "Plan it", []);
  await mockBackend.dispatch({ type: "interrupt_session", sessionId: session });

  const outcome = await mockBackend.dispatch({
    type: "create_pull_request",
    streamId: id,
    title: "Ship it",
    body: "",
    draft: false,
    commitRemaining: false,
  });
  if (outcome.type !== "pull_request_recorded") throw new Error("Expected a pull request");
  expect(outcome.stream.kind).toBe("delivery");
  const detail = await mockBackend.streamDetail(id);
  expect(detail.summary.stream.kind).toBe("delivery");
  expect(
    detail.events.filter(({ payload }) => payload.type === "stream_kind_changed"),
  ).toMatchObject([{ payload: { from: "issue", to: "delivery" } }]);
});

it("keeps attached files when Plan continues a session", async () => {
  const id = await createStream("Plan with files", "issue");
  const detail = await mockBackend.streamDetail(id);
  const settings = await mockBackend.settings();
  await mockBackend.dispatch({
    type: "set_settings",
    settings: {
      ...settings,
      sessionReuse: [{ repositoryId: detail.summary.stream.repositoryId, action: "stream_work" }],
    },
  });
  try {
    const first = await plan(id, "Plan it", ["/tmp/first.png"]);
    await mockBackend.dispatch({ type: "interrupt_session", sessionId: first });
    const second = await plan(id, "Now this", ["/tmp/second.png"]);
    expect(second).toBe(first);
    const [opening, followUp] = await messages(first);
    expect(opening).toContain("/tmp/first.png");
    expect(followUp).toContain("Now this");
    expect(followUp).toContain("/tmp/second.png");
    await mockBackend.dispatch({ type: "interrupt_session", sessionId: first });
  } finally {
    await mockBackend.dispatch({ type: "set_settings", settings });
  }
});

it("marks Plan's session, and only Plan's", async () => {
  const id = await createStream("Plan and chat", "issue");
  const planned = await plan(id, "Plan it", []);
  await mockBackend.dispatch({ type: "interrupt_session", sessionId: planned });
  const chat = await mockBackend.dispatch({
    type: "start_session",
    streamId: id,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: "hang",
    files: [],
    model: null,
    effort: null,
  });
  if (chat.type !== "session_started") throw new Error("Expected a session");
  await mockBackend.dispatch({ type: "interrupt_session", sessionId: chat.session.id });
  const { sessions } = await mockBackend.streamDetail(id);
  const planning = new Map(sessions.map((summary) => [summary.session.id, summary.planning]));
  expect(planning.get(planned)).toBe(true);
  expect(planning.get(chat.session.id)).toBe(false);
});

it("records a steer with its attached files, as the core does", async () => {
  const streams = await mockBackend.listStreams();
  const details = await Promise.all(
    streams.map(({ stream }) => mockBackend.streamDetail(stream.id)),
  );
  const session = details
    .flatMap((detail) => detail.sessions.map((summary) => summary.session))
    .find(({ state, provider }) => state === "working" && provider !== "antigravity");
  if (!session) throw new Error("Missing a working mock session");
  await mockBackend.dispatch({
    type: "steer_session",
    sessionId: session.id,
    text: " Look ",
    files: ["/a.png"],
  });
  const { items } = await mockBackend.sessionDetail(session.id);
  expect(items.flatMap(({ item }) => (item.type === "user_message" ? [item.text] : []))).toContain(
    promptText("Look", ["/a.png"]),
  );
});

it("pins and unpins a stream in the mock backend and records events without duplicates", async () => {
  const id = await createStream("Pin me", "delivery");
  const pinned = await mockBackend.dispatch({
    type: "set_stream_pinned",
    streamId: id,
    pinned: true,
  });
  if (pinned.type !== "stream_pinned_set") throw new Error("Expected stream_pinned_set");
  expect(pinned.stream.pinnedAt).not.toBeNull();

  // Pinning again is a no-op and preserves pinnedAt.
  const again = await mockBackend.dispatch({
    type: "set_stream_pinned",
    streamId: id,
    pinned: true,
  });
  if (again.type !== "stream_pinned_set") throw new Error("Expected stream_pinned_set");
  expect(again.stream.pinnedAt).toBe(pinned.stream.pinnedAt);

  const unpinned = await mockBackend.dispatch({
    type: "set_stream_pinned",
    streamId: id,
    pinned: false,
  });
  if (unpinned.type !== "stream_pinned_set") throw new Error("Expected stream_pinned_set");
  expect(unpinned.stream.pinnedAt).toBeNull();

  const detail = await mockBackend.streamDetail(id);
  expect(detail.summary.stream.pinnedAt).toBeNull();
  expect(
    detail.events.filter(({ payload }) => payload.type === "stream_pinned_changed"),
  ).toMatchObject([{ payload: { pinned: false } }, { payload: { pinned: true } }]);
});

it("says which step a working stream is on and what its agent is doing, as the core does", async () => {
  const streams = await mockBackend.listStreams();
  const nextAction = (title: string) =>
    streams.find((summary) => summary.stream.title === title)?.readiness.nextAction;
  expect(nextAction("Gift cards")).toBe("Build · reading charge.ts");
  expect(nextAction("Lesson reminders")).toBe("Agent review · reading schedule.ts");
  expect(nextAction("Refund a cancelled lesson")).toBe(
    "Address comments · running the refund tests",
  );
});

it("seeds replies waiting to post: Post with a clean worktree, Update PR with local changes", async () => {
  const streams = await mockBackend.listStreams();
  const lead = async (title: string) => {
    const found = streams.find(({ stream }) => stream.title === title);
    if (!found) throw new Error(`Missing ${title}`);
    const { readiness } = (await mockBackend.streamDetail(found.stream.id)).summary;
    return { rule: readiness.rule, step: readiness.actions[0] };
  };
  const post = await lead("Rename booking emails");
  expect(post.rule).toBe("pr_review_sync_pending");
  expect(post.step?.primary).toBe(true);
  expect(post.step?.action).toMatchObject({
    kind: "run_action",
    name: "Post 1 reply to GitHub",
    action: { type: "sync_review_comments_to_github" },
  });
  const update = await lead("Reword booking reminders");
  expect(update.rule).toBe("pr_push_needed");
  expect(update.step?.primary).toBe(true);
  expect(update.step?.action).toEqual({ kind: "update_pull_request" });
});
