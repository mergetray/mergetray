// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CodeComment } from "../bindings/CodeComment";
import type { StreamCode } from "../bindings/StreamCode";
import type { NextStep } from "../bindings/NextStep";
import type { StreamDetail } from "../bindings/StreamDetail";
import { stream } from "../lib/streamFixture.test-support";
import { cancelCodeFile, requestCodeFile } from "../lib/codeFocus";
import { StreamCodeTab } from "./StreamCodeTab";

const dispatchMutate = vi.fn();
vi.mock("../api", () => ({
  apiErrorOf: vi.fn(),
  backend: { openUrl: vi.fn() },
}));
vi.mock("../api/queries", () => ({
  GIT_REFRESH_MS: 15_000,
  streamCodeQuery: vi.fn(),
  useStreamCode: () => ({ data: code, isPending: false, isError: false, isPlaceholderData: false }),
  useEnvironmentInspection: () => ({}),
  useDispatch: () => ({ mutate: dispatchMutate, isPending: false }),
}));

const comment = (id: string, line: number): CodeComment => ({
  id,
  path: "a.ts",
  side: "new",
  line,
  lineText: `line ${String(line)}`,
  anchor: line,
  author: { type: "person" },
  severity: null,
  reviewId: null,
  body: id,
  edited: false,
  status: "open",
  resolvedBy: null,
  fixingBy: null,
  createdAt: 0,
  replies: [
    {
      id: `${id}-reply`,
      author: { type: "person" },
      body: "Saved reply",
      edited: false,
      createdAt: 0,
      githubCommentId: null,
      githubUrl: null,
      pendingSync: false,
    },
  ],
  github: null,
});
const code: StreamCode = {
  branch: "review",
  baseBranch: "main",
  baseCommit: "base",
  commits: [],
  uncommittedFiles: 0,
  stagedFiles: 0,
  unstagedFiles: 0,
  untrackedFiles: 0,
  lastTurn: null,
  reviews: [],
  openComments: 2,
  unlistedComments: [],
  operationInProgress: false,
  merged: null,
  excludedPaths: ["generated.txt"],
  files: [
    {
      path: "generated.txt",
      oldPath: null,
      isNew: true,
      staging: null,
      binary: false,
      conflicted: false,
      additions: 1,
      deletions: 0,
      comments: [],
      hunks: [],
    },
    {
      path: "a.ts",
      oldPath: null,
      isNew: false,
      staging: null,
      binary: false,
      conflicted: false,
      additions: 1,
      deletions: 0,
      comments: [comment("first", 280), comment("second", 281)],
      hunks: [
        {
          header: "@@ -1,300 +1,300 @@",
          lines: Array.from({ length: 300 }, (_, i) => ({
            kind: i === 279 ? "addition" : "context",
            oldLine: i === 279 ? null : i + 1,
            newLine: i + 1,
            text: `line ${String(i + 1)}`,
          })),
        },
      ],
    },
  ],
};
const detail: StreamDetail = {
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
  summary: stream("review"),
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

const originalFiles = code.files;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

function element<T extends Element>(selector: string, type: new () => T): T {
  const found = host.querySelector(selector);
  if (!(found instanceof type)) throw new Error(`Missing ${selector}`);
  return found;
}
const button = (selector: string) => element(selector, HTMLButtonElement);
const textarea = (label: string) => element(`textarea[aria-label="${label}"]`, HTMLTextAreaElement);

async function interact(run: () => void) {
  await act(() => {
    run();
    return Promise.resolve();
  });
}

async function typeText(field: HTMLTextAreaElement | HTMLInputElement, text: string) {
  const prototype =
    field instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(prototype, "value")?.set?.bind(field);
  if (!setter) throw new Error("Missing native input setter");
  await interact(() => {
    setter(text);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

beforeEach(async () => {
  code.files = originalFiles;
  code.unlistedComments = [];
  code.operationInProgress = false;
  code.merged = null;
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("matchMedia", () => ({
    matches: true,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  host = document.createElement("div");
  host.className = "stream-tab-scroll";
  document.body.append(host);
  root = createRoot(host);
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} />
      </QueryClientProvider>,
    );
  });
});
afterEach(async () => {
  await interact(() => {
    root.unmount();
  });
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

/** The detail with readiness leading with `steps`. */
function readinessLeads(steps: NextStep[]): StreamDetail {
  return {
    ...detail,
    summary: {
      ...detail.summary,
      readiness: { ...detail.summary.readiness, category: "needs_you", actions: steps },
    },
  };
}
const postStep: NextStep = {
  action: {
    kind: "run_action",
    name: "Post 1 reply to GitHub",
    action: { type: "sync_review_comments_to_github", streamId: "review", commentIds: [] },
  },
  primary: true,
  unavailable: null,
  caution: null,
};
const updateStep: NextStep = {
  action: { kind: "update_pull_request" },
  primary: true,
  unavailable: null,
  caution: null,
};

async function renderWith(shown: StreamDetail) {
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={shown} onOpenSession={() => undefined} />
      </QueryClientProvider>,
    );
  });
}

function pendingReply(): CodeComment {
  return {
    ...comment("gh-pending", 280),
    author: { type: "github", login: "mona", isBot: false },
    status: "resolved",
    resolvedBy: { type: "person" },
    replies: [
      {
        id: "gh-pending-reply",
        author: { type: "person" },
        body: "Fixed.",
        edited: false,
        createdAt: 0,
        githubCommentId: null,
        githubUrl: null,
        pendingSync: true,
      },
    ],
    github: {
      threadId: "PRRT_9",
      url: null,
      resolved: false,
      outdated: false,
      pendingSync: true,
      pendingStatus: "resolve",
    },
  };
}

function withPendingReply() {
  const firstFile = code.files[0];
  const baseFile = code.files[1];
  if (firstFile === undefined || baseFile === undefined) throw new Error("Missing a.ts fixture");
  code.files = [firstFile, { ...baseFile, comments: [pendingReply()] }];
}

const headButtons = () => [...host.querySelectorAll<HTMLButtonElement>(".code-head button")];

it("offers Update PR instead of posting when readiness says to update the pull request", async () => {
  dispatchMutate.mockReset();
  withPendingReply();
  await renderWith(readinessLeads([updateStep]));

  const labels = headButtons().map((b) => b.textContent);
  expect(labels).toContain("Update PR");
  expect(labels.some((label) => label.includes("to GitHub"))).toBe(false);

  await interact(() => {
    headButtons()
      .find((b) => b.textContent === "Update PR")
      ?.click();
  });
  expect(document.body.textContent).toContain("Update pull request");
  expect(dispatchMutate).not.toHaveBeenCalled();
});

it("disables an unavailable Update PR step with its hint and doesn't open the dialog", async () => {
  withPendingReply();
  const hint = "Waiting for checks to finish";
  await renderWith(readinessLeads([{ ...updateStep, unavailable: hint }]));
  const update = headButtons().find((b) => b.textContent === "Update PR");
  expect(update?.disabled).toBe(true);
  expect(update?.title).toBe(hint);
  await interact(() => {
    update?.click();
  });
  expect(document.body.textContent).not.toContain("Update pull request");
});

it("disables an unavailable Post step with its hint and doesn't post", async () => {
  dispatchMutate.mockReset();
  withPendingReply();
  const hint = "GitHub isn't connected";
  await renderWith(readinessLeads([{ ...postStep, unavailable: hint }]));
  const post = headButtons().find((b) => b.textContent === "Post 1 reply to GitHub");
  expect(post?.disabled).toBe(true);
  expect(post?.title).toBe(hint);
  await interact(() => {
    post?.click();
  });
  expect(dispatchMutate).not.toHaveBeenCalled();
});

it("has no solid button when readiness's step is neither posting nor updating", async () => {
  withPendingReply();
  await renderWith(readinessLeads([]));
  const labels = headButtons().map((b) => b.textContent);
  expect(labels).not.toContain("Update PR");
  expect(labels.some((label) => label.includes("to GitHub"))).toBe(false);
});

it("ignores a step readiness doesn't lead with", async () => {
  withPendingReply();
  await renderWith(readinessLeads([{ ...postStep, primary: false }]));
  expect(headButtons().some((b) => b.textContent === "Post 1 reply to GitHub")).toBe(false);
});

function sourceCard() {
  const card = [...host.querySelectorAll<HTMLDetailsElement>("details.dfile")].find(
    (d) => d.querySelector(".dfile-path")?.textContent === "a.ts",
  );
  if (!card) throw new Error("Missing a.ts");
  return card;
}

it("retains new comments, replies, and edits when context changes chunk boundaries", async () => {
  await interact(() => {
    button('[aria-label="Comment on line 279"]').click();
  });
  await typeText(textarea("New comment"), "New draft");
  await typeText(element('[data-comment-id="first"] input', HTMLInputElement), "Reply draft");
  await interact(() => {
    button('[data-comment-id="first"] .ct-tool').click();
  });
  await typeText(
    element('[data-comment-id="first"] textarea', HTMLTextAreaElement),
    "Comment edit",
  );
  await interact(() => {
    button('[data-comment-id="second"] .ct-reply .ct-tool').click();
  });
  await typeText(element('[data-comment-id="second"] textarea', HTMLTextAreaElement), "Reply edit");
  const retained = () => {
    expect(textarea("New comment").value).toBe("New draft");
    expect(element('[data-comment-id="first"] input', HTMLInputElement).value).toBe("Reply draft");
    expect(element('[data-comment-id="first"] textarea', HTMLTextAreaElement).value).toBe(
      "Comment edit",
    );
    expect(element('[data-comment-id="second"] textarea', HTMLTextAreaElement).value).toBe(
      "Reply edit",
    );
  };
  retained();
  await interact(() => {
    button(".gxbtn").click();
  });
  retained();
  await interact(() => {
    button('[aria-label="Expand all lines"]').click();
  });
  retained();
  await interact(() => {
    button('[aria-label="Collapse unchanged lines"]').click();
  });
  retained();
});

it("opens a saved folded file for an explicit finding jump, including a virtualized chunk", async () => {
  await interact(() => {
    root.unmount();
  });
  localStorage.setItem('mergetray.diffCollapsed.["review","a.ts"]', "true");
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {
        /* Keep all chunks outside the viewport. */
      }
      disconnect() {
        /* No observer remains. */
      }
    },
  );
  root = createRoot(host);
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab
          detail={detail}
          onOpenSession={() => undefined}
          focusComment={{ id: "first" }}
        />
      </QueryClientProvider>,
    );
  });
  expect(sourceCard().open).toBe(true);
  expect(host.querySelector('[data-comment-id="first"]')).not.toBeNull();
  expect(localStorage.getItem('mergetray.diffCollapsed.["review","a.ts"]')).toBe("true");
});

it("hides zero deletions on addition-only diffs and aligns Code toolbar buttons", () => {
  // Both fixture files have additions > 0 and deletions === 0, so no red −0 renders.
  expect(host.querySelectorAll(".diff-delete")).toHaveLength(0);
  const buttons = [...host.querySelectorAll<HTMLButtonElement>(".code-head-title button")];
  const autoCollapse = buttons.find((item) => item.textContent === "Auto collapse");
  const expandAll = buttons.find((item) => item.textContent === "Expand all files");
  const collapseAll = buttons.find((item) => item.textContent === "Collapse all files");
  expect(autoCollapse?.dataset["variant"]).toBe("ghost");
  expect(expandAll?.dataset["variant"]).toBe("ghost");
  expect(collapseAll?.dataset["variant"]).toBe("ghost");
});

it("renders GitHub review threads with pending sync badges and dispatches GitHub sync", async () => {
  dispatchMutate.mockReset();
  const ghComment: CodeComment = {
    ...comment("gh-thread", 280),
    author: { type: "github", login: "mona", isBot: false },
    body: "Guard against null here.",
    status: "resolved",
    resolvedBy: { type: "person" },
    replies: [
      {
        id: "gh-reply-local",
        author: { type: "person" },
        body: "Added null guard.",
        edited: false,
        createdAt: 0,
        githubCommentId: null,
        githubUrl: null,
        pendingSync: true,
      },
    ],
    github: {
      threadId: "PRRT_1",
      url: "https://github.com/acme/widgets/pull/1#r1",
      resolved: false,
      outdated: false,
      pendingSync: true,
      pendingStatus: "resolve",
    },
  };
  const firstFile = code.files[0];
  const baseFile = code.files[1];
  if (firstFile === undefined || baseFile === undefined) throw new Error("Missing a.ts fixture");
  const needsNote: CodeComment = {
    ...ghComment,
    id: "needs-note",
    status: "wont_fix",
    replies: comment("needs-note", 281).replies,
    github: {
      threadId: "PRRT_2",
      url: null,
      resolved: false,
      outdated: false,
      pendingSync: true,
      pendingStatus: "needs_wont_fix_note",
    },
  };
  code.files = [firstFile, { ...baseFile, comments: [ghComment, needsNote] }];
  await renderWith(readinessLeads([postStep]));

  // Readiness's step posts everything pending on GitHub threads at once.
  const buttons = [...host.querySelectorAll<HTMLButtonElement>("button")];
  const batchSync = buttons.find((b) => b.textContent === "Post 1 reply to GitHub");
  expect(batchSync).toBeDefined();
  expect(host.textContent).toContain("@mona");
  expect(host.textContent).toContain("Not posted to GitHub");
  expect(host.textContent).not.toContain("Pending sync");
  // GitHub-authored root comment cannot be edited/deleted.
  const rootMeta = host.querySelector('[data-comment-id="gh-thread"] .ct-meta');
  expect(rootMeta?.textContent).not.toContain("Delete");

  await interact(() => {
    batchSync?.click();
  });
  expect(dispatchMutate).toHaveBeenCalledWith(
    {
      type: "sync_review_comments_to_github",
      streamId: "review",
      commentIds: [],
    },
    expect.anything(),
  );
});

it("renders CodeRabbit review comments as cleaned Markdown in open and collapsed threads", async () => {
  const coderabbitBody = [
    "<!-- coderabbit-ai-generated:v1 -->",
    "",
    '**<picture><img src="https://example.com/amber-16.svg" alt=""></picture> Minor** · **Quick win**',
    "",
    "Return `scan_after` as the resume cursor.",
    "",
    "<!-- This is an auto-generated comment by CodeRabbit -->",
  ].join("\n");
  const openComment: CodeComment = {
    ...comment("cr-open", 280),
    author: { type: "github", login: "coderabbitai", isBot: true },
    body: coderabbitBody,
    status: "open",
    github: {
      threadId: "PRRT_cr_open",
      url: "https://github.com/acme/widgets/pull/1#r10",
      resolved: false,
      outdated: false,
      pendingSync: false,
      pendingStatus: null,
    },
  };
  const resolvedComment: CodeComment = {
    ...openComment,
    id: "cr-resolved",
    line: 281,
    anchor: 281,
    status: "resolved",
    resolvedBy: { type: "person" },
    github: {
      threadId: "PRRT_cr_resolved",
      url: "https://github.com/acme/widgets/pull/1#r11",
      resolved: true,
      outdated: false,
      pendingSync: false,
      pendingStatus: null,
    },
  };
  const firstFile = code.files[0];
  const baseFile = code.files[1];
  if (firstFile === undefined || baseFile === undefined) throw new Error("Missing a.ts fixture");
  code.files = [firstFile, { ...baseFile, comments: [openComment, resolvedComment] }];
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} />
      </QueryClientProvider>,
    );
  });

  const openThread = host.querySelector('[data-comment-id="cr-open"] .ct-body');
  expect(openThread?.textContent).not.toContain("<!--");
  expect(openThread?.textContent).not.toContain("<picture");
  expect(openThread?.querySelector("strong")?.textContent).toBe("Minor");
  expect(openThread?.querySelector("code")?.textContent).toBe("scan_after");

  const collapsedSummary = host.querySelector('[data-comment-id="cr-resolved"] .ct-sum');
  expect(collapsedSummary?.textContent).not.toContain("<!--");
  expect(collapsedSummary?.textContent).not.toContain("<picture");
  expect(collapsedSummary?.textContent).toContain("Minor");
  expect(collapsedSummary?.textContent).toContain("Return scan_after");
});

it("says where a merged stream's branch went instead of what it's ahead of", async () => {
  expect(host.querySelector(".code-head-meta")?.textContent).toContain("review → main");
  code.merged = { into: "main", commit: "2b7a440c0ffee" };
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} />
      </QueryClientProvider>,
    );
  });
  const meta = host.querySelector(".code-head-meta")?.textContent;
  expect(meta).toContain("Merged into main as 2b7a440 · 0 commits");
  expect(meta).not.toContain("→");
});

it("suppresses live typing animation in the Code tab while a git operation is in progress", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
  const targetFile = code.files[1];
  if (targetFile === undefined) throw new Error("Missing a.ts fixture");
  const live = {
    now: 1100,
    edits: [
      {
        key: "worktree:1000\na.ts",
        sessionId: null,
        path: "a.ts",
        status: "completed" as const,
        itemId: null,
        before: null,
        after: targetFile,
        lines: targetFile.hunks.flatMap((hunk) => hunk.lines),
        settled: new Set<number>(),
        typeFrom: 1000,
        typeFor: 1000,
      },
    ],
  };

  code.operationInProgress = false;
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} live={live} />
      </QueryClientProvider>,
    );
  });
  expect(host.querySelector('[aria-label="Writing a.ts"]')).not.toBeNull();

  code.operationInProgress = true;
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} live={live} />
      </QueryClientProvider>,
    );
  });
  expect(host.querySelector('[aria-label="Writing a.ts"]')).toBeNull();
  expect(host.querySelector('[aria-label="Diff for a.ts"]')).not.toBeNull();
});

async function showFileFromElsewhere(container: HTMLElement) {
  await interact(() => {
    root.unmount();
  });
  localStorage.setItem('mergetray.diffCollapsed.["review","a.ts"]', "true");
  root = createRoot(container);
  await interact(() => {
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <StreamCodeTab detail={detail} onOpenSession={() => undefined} />
      </QueryClientProvider>,
    );
  });
  const card = [...container.querySelectorAll<HTMLDetailsElement>("details.dfile")].find(
    (d) => d.querySelector(".dfile-path")?.textContent === "a.ts",
  );
  if (!card) throw new Error("Missing a.ts");
  expect(card.open).toBe(false);
  // Another stream's request isn't this tab's to show.
  await interact(() => {
    requestCodeFile("other", "a.ts");
  });
  expect(card.open).toBe(false);
  cancelCodeFile("other");
  await interact(() => {
    requestCodeFile("review", "a.ts");
  });
  return card;
}

it("opens a file asked for from elsewhere", async () => {
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
    run(0);
    return 0;
  });
  const card = await showFileFromElsewhere(host);
  expect(card.open).toBe(true);
});

it("opens a file asked for from elsewhere in an undocked Code panel", async () => {
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
    run(0);
    return 0;
  });
  // An undocked panel draws into its own window's page, not this one.
  const page = document.implementation.createHTMLDocument("Code");
  const popout = page.createElement("div");
  popout.className = "stream-tab-scroll";
  page.body.append(popout);
  const card = await showFileFromElsewhere(popout);
  expect(card.open).toBe(true);
});
