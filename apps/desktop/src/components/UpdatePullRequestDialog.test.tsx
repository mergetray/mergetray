// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { CodeComment } from "../bindings/CodeComment";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import { stream } from "../lib/streamFixture.test-support";
import { UpdatePullRequestDialog } from "./UpdatePullRequestDialog";

type Mutate = (
  action: Action,
  options: {
    onSuccess: (outcome: Pick<ActionOutcome, "type"> & { repliesError?: unknown }) => void;
  },
) => void;
const dispatchMutate = vi.fn<Mutate>();
let currentCode: StreamCode;

vi.mock("../api", () => ({ apiErrorOf: (error: unknown) => error, backend: {} }));
vi.mock("../api/queries", () => ({
  useStreamCode: () => ({
    data: currentCode,
    isPending: false,
    isError: false,
    isFetching: false,
  }),
  useDispatch: () => ({ mutate: dispatchMutate, isPending: false, isError: false, error: null }),
}));

function makeDetail(): StreamDetail {
  return {
    attachedWorkflow: {
      run: null,
      now: null,
      stopsNext: [],
      choices: [],
      newerVersion: false,
      defaultWorkflow: "manual",
      defaultReviewWorkflow: "teammate-pr",
      manualWorkflow: "manual",
      buildAction: null,
      reviewSuggestion: null,
      actions: [],
    },
    streamWorkflow: {
      instance: null,
      current: null,
      suggestedTemplate: "deliver",
      deliverStarts: ["planning", "implement"],
      reviewStarts: ["checkout"],
      decisions: [],
      sessionActivity: null,
      sessionActivityError: null,
    },
    summary: stream("stream-pr"),
    repository: null,
    ancestors: [],
    descendants: [],
    links: [],
    commentStates: [],
    actions: [],
    events: [],
    environment: null,
    terminals: [],
    sessions: [],
    pullRequest: null,
    pullRequestPreparation: null,
    pullRequestNeedsYou: false,
    fixedReviewThreads: 0,
    reviewActions: [],
    localCommentActions: [],
    localReviewActions: [],
    branchUpdateActions: [],
    readSources: [],
    context: { revision: 0, proposals: [] },
    contextThreads: [],
    hasStoredFiles: false,
  };
}

function thread(
  id: string,
  status: CodeComment["status"],
  reply: string | null,
  pendingStatus: NonNullable<CodeComment["github"]>["pendingStatus"],
): CodeComment {
  return {
    id,
    path: `${id}.ts`,
    side: "new",
    line: 4,
    lineText: "",
    anchor: null,
    author: { type: "github", login: "mona", isBot: false },
    severity: null,
    reviewId: null,
    body: `Question about ${id}`,
    edited: false,
    status,
    resolvedBy: null,
    fixingBy: null,
    createdAt: 0,
    replies:
      reply === null
        ? []
        : [
            {
              id: `${id}-reply`,
              author: { type: "agent", sessionId: "s1" },
              body: reply,
              edited: false,
              createdAt: 0,
              githubCommentId: null,
              githubUrl: null,
              pendingSync: true,
            },
          ],
    github: {
      threadId: id,
      url: null,
      resolved: false,
      outdated: false,
      pendingSync: true,
      pendingStatus,
    },
  };
}

let host: HTMLDivElement;
let root: Root;
const onClose = vi.fn();

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dispatchMutate.mockReset();
  onClose.mockReset();
  currentCode = {
    branch: "feat/pr",
    baseBranch: "origin/main",
    baseCommit: "abc123",
    commits: [],
    uncommittedFiles: 0,
    untrackedFiles: 0,
    stagedFiles: 0,
    unstagedFiles: 0,
    files: [],
    excludedPaths: [],
    lastTurn: null,
    reviews: [],
    openComments: 0,
    unlistedComments: [
      thread("fixed", "resolved", "Added a guard.", "resolve"),
      thread("declined", "wont_fix", "Old clients need it.", "resolve"),
      thread("no-reason", "wont_fix", null, "needs_wont_fix_note"),
    ],
    operationInProgress: false,
    merged: null,
  };
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() => {
    root.render(<UpdatePullRequestDialog detail={makeDetail()} onClose={onClose} />);
  });
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

function primary() {
  const buttons = document.querySelectorAll<HTMLButtonElement>(".button-primary");
  expect(buttons).toHaveLength(1);
  const button = buttons[0];
  if (button === undefined) throw new Error("Missing the primary button");
  return button;
}

it("lists the replies it will post, won't fix first, and sends only those", () => {
  const items = [...document.querySelectorAll('[aria-label="Replies to post"] li')];
  expect(items).toHaveLength(2);
  expect(items[0]?.textContent).toContain("Won’t fix");
  expect(items[0]?.textContent).toContain("Old clients need it.");
  expect(items[1]?.textContent).toContain("Added a guard.");
  expect(document.body.textContent).toContain("your GitHub account");
  expect(document.body.textContent).toContain("1 won’t-fix thread needs a reason");

  act(() => {
    primary().click();
  });
  expect(dispatchMutate.mock.calls[0]?.[0]).toMatchObject({
    type: "update_pull_request",
    replyCommentIds: ["declined", "fixed"],
  });
});

it("closes once everything is posted", () => {
  act(() => {
    primary().click();
  });
  act(() => {
    dispatchMutate.mock.calls[0]?.[1].onSuccess({
      type: "pull_request_updated",
      repliesError: null,
    });
  });
  expect(onClose).toHaveBeenCalledOnce();
});

it("says nothing is left to post when the error leaves no replies waiting", () => {
  act(() => {
    primary().click();
  });
  currentCode = { ...currentCode, unlistedComments: [] };
  act(() => {
    dispatchMutate.mock.calls[0]?.[1].onSuccess({
      type: "pull_request_updated",
      repliesError: { kind: "source", message: "GitHub is down.", detail: null },
    });
  });
  expect(onClose).not.toHaveBeenCalled();
  expect(document.body.textContent).toContain("no replies are left to post");
  expect(document.body.textContent).not.toContain("replies were posted");
  expect(document.body.textContent).toContain("GitHub is down.");
  expect(document.body.textContent).not.toContain("weren’t posted");
  expect(document.querySelector('[aria-label="Replies to post"]')).toBeNull();
  expect(primary().textContent).toBe("Close");
  expect(primary().disabled).toBe(false);
  act(() => {
    primary().click();
  });
  expect(onClose).toHaveBeenCalledOnce();
  expect(dispatchMutate).toHaveBeenCalledOnce();
});

it("says the push worked when posting fails, and posts again from there", () => {
  act(() => {
    primary().click();
  });
  act(() => {
    dispatchMutate.mock.calls[0]?.[1].onSuccess({
      type: "pull_request_updated",
      repliesError: { kind: "source", message: "GitHub is down.", detail: null },
    });
  });
  expect(onClose).not.toHaveBeenCalled();
  expect(document.body.textContent).toContain("Your changes were pushed");
  expect(document.body.textContent).toContain("GitHub is down.");
  expect(primary().textContent).toBe("Post 2 replies to GitHub");
  act(() => {
    primary().click();
  });
  expect(dispatchMutate.mock.calls[1]?.[0]).toMatchObject({
    type: "sync_review_comments_to_github",
    commentIds: ["declined", "fixed"],
  });
  act(() => {
    dispatchMutate.mock.calls[1]?.[1].onSuccess({ type: "pull_request_recorded" });
  });
  expect(onClose).toHaveBeenCalledOnce();
});
