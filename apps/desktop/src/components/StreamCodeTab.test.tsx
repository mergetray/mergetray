// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CodeComment } from "../bindings/CodeComment";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import { stream } from "../lib/streamFixture.test-support";
import { commentChip, StreamCodeTab } from "./StreamCodeTab";

vi.mock("../api", () => ({ apiErrorOf: vi.fn() }));
vi.mock("../api/queries", () => ({
  GIT_REFRESH_MS: 15_000,
  streamCodeQuery: vi.fn(),
  useStreamCode: () => ({ data: code, isPending: false, isError: false, isPlaceholderData: false }),
  useEnvironmentInspection: () => ({}),
  useDispatch: () => ({ mutate: vi.fn(), isPending: false }),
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
    },
  ],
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
  pullRequestNeedsYou: false,
  fixedReviewThreads: 0,
  reviewActions: [],
  localCommentActions: [],
  localReviewActions: [],
  branchUpdateActions: [],
  readSources: [],
  context: { revision: 0, proposals: [] },
  contextThreads: [],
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
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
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

it("sums up a file's comments: the open ones, or else how they ended", () => {
  const withStatus = (id: string, status: CodeComment["status"]) => ({
    ...comment(id, 1),
    status,
  });
  expect(commentChip([withStatus("a", "open")])).toBe("1 open comment");
  expect(
    commentChip([withStatus("a", "open"), withStatus("b", "open"), withStatus("c", "resolved")]),
  ).toBe("2 open comments");
  expect(commentChip([withStatus("a", "resolved")])).toBe("1 comment resolved");
  expect(commentChip([withStatus("a", "wont_fix"), withStatus("b", "wont_fix")])).toBe(
    "2 comments won’t fix",
  );
  expect(
    commentChip([
      withStatus("a", "resolved"),
      withStatus("b", "resolved"),
      withStatus("c", "wont_fix"),
    ]),
  ).toBe("2 comments resolved · 1 comment won’t fix");
});
