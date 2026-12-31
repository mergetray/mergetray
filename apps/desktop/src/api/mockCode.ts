/** Presentation fixtures only. Git behavior is covered by core tests. */
import type { Environment } from "../bindings/Environment";
import type { CodeFile } from "../bindings/CodeFile";
import type { CodeScope } from "../bindings/CodeScope";
import type { CodeLine } from "../bindings/CodeLine";
import type { Action } from "../bindings/Action";
import type { StreamCode } from "../bindings/StreamCode";

import type { CodeReview } from "../bindings/CodeReview";
import type { CodeComment } from "../bindings/CodeComment";

const states = new Map<string, { files: CodeFile[]; commits: StreamCode["commits"] }>();

/** A file from a real `git diff`, with its own diff text for a session's edit rows. */
export type DiffFile = CodeFile & { diff: string };

/** Files from a unified diff (`git diff`), so a stream can show real changes. */
export function parseUnifiedDiff(text: string): DiffFile[] {
  const files: DiffFile[] = [];
  let file: DiffFile | null = null;
  let hunk: CodeFile["hunks"][number] | null = null;
  let oldLine = 0;
  let newLine = 0;
  for (const line of text.split("\n")) {
    if (line.startsWith("diff --git ")) {
      file = {
        path: / b\/(.+)$/.exec(line)?.[1] ?? "",
        oldPath: null,
        isNew: false,
        staging: "unstaged",
        binary: false,
        conflicted: false,
        comments: [],
        additions: 0,
        deletions: 0,
        hunks: [],
        diff: "",
      };
      files.push(file);
      hunk = null;
      continue;
    }
    if (file === null) continue;
    if (line.startsWith("new file mode")) file.isNew = true;
    const header = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
    if (header) {
      oldLine = Number(header[1]);
      newLine = Number(header[2]);
      hunk = { header: line, lines: [] };
      file.hunks.push(hunk);
      file.diff += `${line}\n`;
      continue;
    }
    if (hunk === null) continue;
    if (line.startsWith("+")) {
      hunk.lines.push({ kind: "addition", oldLine: null, newLine: newLine++, text: line.slice(1) });
      file.additions += 1;
    } else if (line.startsWith("-")) {
      hunk.lines.push({ kind: "deletion", oldLine: oldLine++, newLine: null, text: line.slice(1) });
      file.deletions += 1;
    } else if (line.startsWith(" ")) {
      hunk.lines.push({
        kind: "context",
        oldLine: oldLine++,
        newLine: newLine++,
        text: line.slice(1),
      });
    } else if (line.startsWith("\\ ")) {
      hunk.lines.push({ kind: "no_newline", oldLine: null, newLine: null, text: line.slice(2) });
    } else {
      continue;
    }
    file.diff += `${line}\n`;
  }
  return files;
}

/** Streams that show real, uncommitted changes instead of the sample checkout. */
const realChanges = new Map<string, CodeFile[]>();

export function setMockCodeChanges(streamId: string, files: CodeFile[]) {
  realChanges.set(streamId, files);
}

function realCode(
  environment: Environment,
  scope: CodeScope,
  session: { id: string; title: string } | null,
  files: CodeFile[],
): StreamCode {
  const comments = mockComments(environment.streamId);
  const shown =
    scope.type === "staged" || (scope.type === "last_turn" && session === null) ? [] : files;
  return {
    branch: environment.branch,
    baseBranch: environment.baseRef,
    baseCommit: environment.baseCommit,
    commits: [],
    uncommittedFiles: files.length,
    stagedFiles: 0,
    unstagedFiles: files.length,
    untrackedFiles: files.filter((file) => file.isNew).length,
    files: shown.map((file) => ({
      ...file,
      comments: comments
        .filter((comment) => comment.path === file.path)
        .map((comment) => ({
          ...comment,
          anchor:
            file.hunks
              .flatMap((hunk) => hunk.lines)
              .find((line) => line.text === comment.lineText && line.newLine !== null)?.newLine ??
            null,
        })),
    })),
    excludedPaths: [],
    lastTurn: null,
    reviews: mockReviews(environment.streamId),
    openComments: comments.filter((comment) => comment.status === "open").length,
    unlistedComments: comments.filter(
      (comment) => !shown.some((file) => file.path === comment.path),
    ),
    operationInProgress: false,
    merged: null,
  };
}

const sha = "a13bc902d3e43de86f556b60897aadc672168a44";

export function mockCode(
  environment: Environment,
  scope: CodeScope,
  /** A session on the stream, for the last turn to come from. */
  session: { id: string; title: string } | null,
): StreamCode {
  const real = realChanges.get(environment.streamId);
  if (real !== undefined) return realCode(environment, scope, session, real);
  const lines: CodeLine[] = [];
  const source = [
    'import { buildOrder, pay, validate } from "./orders";',
    "",
    "export interface CheckoutOptions {",
    "  currency: string;",
    "  customerId: string;",
    "}",
    "",
    "// Keep validation close to the payment boundary.",
    "// Orders must be valid before reaching the provider.",
    "export function checkout(options: CheckoutOptions) {",
  ];
  source.forEach((text, i) => {
    lines.push({ kind: "context", oldLine: i + 1, newLine: i + 1, text });
  });
  lines.push({ kind: "deletion", oldLine: 11, newLine: null, text: "  return pay(options);" });
  const added = ["commit", "committed"].includes(scope.type)
    ? ["  const order = buildOrder(options);", "  return pay(order);"]
    : ["  const order = buildOrder(options);", "  validate(order);", "  return pay(order);"];
  added.forEach((text, i) => {
    lines.push({ kind: "addition", oldLine: null, newLine: 11 + i, text });
  });
  lines.push({ kind: "context", oldLine: 12, newLine: 11 + added.length, text: "}" });
  const files: CodeFile[] =
    // The uncommitted change stands in for the working-tree lenses and the last turn.
    ["uncommitted", "unstaged", "staged", "last_turn"].includes(scope.type)
      ? [
          {
            path: "src/checkout.ts",
            oldPath: null,
            isNew: false,
            staging: scope.type === "last_turn" ? null : "partly",
            binary: false,
            conflicted: false,
            comments: [],
            additions: 1,
            deletions: 0,
            hunks: [
              {
                header: "@@ -10,4 +10,5 @@",
                lines: [
                  {
                    kind: "context",
                    oldLine: 10,
                    newLine: 10,
                    text: "export function checkout(options: CheckoutOptions) {",
                  },
                  {
                    kind: "context",
                    oldLine: 11,
                    newLine: 11,
                    text: "  const order = buildOrder(options);",
                  },
                  { kind: "addition", oldLine: null, newLine: 12, text: "  validate(order);" },
                  { kind: "context", oldLine: 12, newLine: 13, text: "  return pay(order);" },
                  { kind: "context", oldLine: 13, newLine: 14, text: "}" },
                ],
              },
            ],
          },
        ]
      : [
          {
            path: "src/checkout.ts",
            oldPath: null,
            isNew: false,
            staging: scope.type === "branch" ? "partly" : null,
            binary: false,
            conflicted: false,
            comments: [],
            additions: added.length,
            deletions: 1,
            hunks: [{ header: "@@ -1,12 +1,14 @@", lines }],
          },
          {
            path: "src/checkout.test.ts",
            oldPath: null,
            isNew: true,
            staging: null,
            binary: false,
            conflicted: false,
            comments: [],
            additions: 5,
            deletions: 0,
            hunks: [
              {
                header: "@@ -0,0 +1,5 @@",
                lines: [
                  'import { checkout } from "./checkout";',
                  "",
                  'test("checkout validates before paying", () => {',
                  '  expect(() => checkout({ currency: "", customerId: "" })).toThrow();',
                  "});",
                ].map((text, i) => ({ kind: "addition", oldLine: null, newLine: i + 1, text })),
              },
            ],
          },
        ];
  const code: StreamCode = {
    branch: environment.branch,
    baseBranch: environment.baseRef,
    baseCommit: environment.baseCommit,
    uncommittedFiles: 1,
    stagedFiles: 1,
    unstagedFiles: 1,
    untrackedFiles: 0,
    reviews: mockReviews(environment.streamId),
    openComments: 0,
    unlistedComments: [],
    operationInProgress: false,
    merged: null,
    lastTurn:
      scope.type === "last_turn" && session !== null
        ? {
            sessionId: session.id,
            sessionTitle: session.title,
            completedAt: Date.now() - 4 * 60_000,
            prompt: "Validate orders before paying, and add a test that fails without it.",
            truncated: false,
          }
        : null,
    commits: [
      {
        sha,
        title: "Build orders before payment",
        author: "Ana Lima",
        committedAt: Date.now() - 2 * 60 * 60_000,
        body: "Prepare the order at the checkout boundary.\n\nRefs #42",
        files: 2,
        additions: 7,
        deletions: 1,
      },
      {
        sha: "b24cd013e4f54ef970667c71908bbde783279b55",
        title: "Add checkout validation",
        author: "Bo Chen",
        committedAt: Date.now() - 3 * 60 * 60_000,
        body: "",
        files: 1,
        additions: 1,
        deletions: 0,
      },
    ],
    excludedPaths: [],
    files: scope.type === "last_turn" && session === null ? [] : files,
  };
  let state = states.get(environment.id);
  if (state === undefined) {
    // Start with a partly staged edit and a new file, so selection and both
    // staging directions can be exercised in the browser preview.
    state = {
      files: [
        {
          path: "src/checkout.ts",
          oldPath: "src/payment.ts",
          isNew: false,
          staging: "partly",
          binary: false,
          conflicted: false,
          comments: [],
          additions: 1,
          deletions: 0,
          hunks: [
            {
              header: "@@ -11,1 +11,2 @@",
              lines: [{ kind: "addition", oldLine: null, newLine: 12, text: "  validate(order);" }],
            },
          ],
        },
        {
          path: "notes.md",
          oldPath: null,
          isNew: true,
          staging: "unstaged",
          binary: false,
          conflicted: false,
          comments: [],
          additions: 1,
          deletions: 0,
          hunks: [
            {
              header: "@@ -0,0 +1 @@",
              lines: [{ kind: "addition", oldLine: null, newLine: 1, text: "Checkout notes" }],
            },
          ],
        },
      ],
      commits: code.commits,
    };
    states.set(environment.id, state);
  }
  code.commits = state.commits;
  code.uncommittedFiles = state.files.length;
  code.stagedFiles = state.files.filter((file) => file.staging !== "unstaged").length;
  code.unstagedFiles = state.files.filter((file) => file.staging !== "staged").length;
  code.untrackedFiles = state.files.filter(
    (file) => file.isNew && file.staging === "unstaged",
  ).length;
  if (["uncommitted", "unstaged", "staged"].includes(scope.type)) {
    code.files = state.files.filter(
      (file) =>
        scope.type === "uncommitted" ||
        (scope.type === "staged" ? file.staging !== "unstaged" : file.staging !== "staged"),
    );
  } else if (scope.type === "branch") {
    code.files = [
      ...files
        .filter((file) => !state.files.some((changed) => changed.path === file.path))
        .map((file) => ({ ...file, staging: null })),
      ...state.files,
    ];
  }
  const comments = mockComments(environment.streamId);
  code.openComments = comments.filter((c) => c.status === "open").length;
  code.files = code.files.map((file) => ({
    ...file,
    comments: comments
      .filter((c) => c.path === file.path)
      .map((c) => {
        const anchor =
          file.hunks
            .flatMap((h) => h.lines)
            .filter((l) => l.text === c.lineText)
            .map((l) => (c.side === "old" ? l.oldLine : l.newLine))
            .filter((n) => n !== null)
            .sort((a, b) => Math.abs(a - c.line) - Math.abs(b - c.line))[0] ?? null;
        return { ...c, anchor };
      }),
  }));
  code.unlistedComments = comments.filter((c) => !code.files.some((f) => f.path === c.path));
  return code;
}

/** Presentation state only; the core tests exercise real Git index semantics. */
export function changeMockCode(
  environment: Environment,
  action: Extract<Action, { type: "stage_files" | "unstage_files" | "commit_changes" }>,
): string | null {
  mockCode(environment, { type: "uncommitted" }, null);
  const state = states.get(environment.id);
  if (state === undefined) return null;
  const paths = new Set(action.paths);
  if (action.type !== "commit_changes") {
    state.files = state.files.map((file) =>
      paths.has(file.path)
        ? { ...file, staging: action.type === "stage_files" ? "staged" : "unstaged" }
        : file,
    );
    return null;
  }
  state.files = state.files.flatMap((file) =>
    !paths.has(file.path)
      ? [file]
      : action.staged && file.staging === "partly"
        ? [{ ...file, staging: "unstaged" }]
        : [],
  );
  const commitSha = crypto.randomUUID().replaceAll("-", "");
  state.commits = [
    {
      sha: commitSha,
      title: action.title,
      body: action.body,
      author: "You",
      committedAt: Date.now(),
      files: paths.size,
      additions: paths.size,
      deletions: 0,
    },
    ...state.commits,
  ];
  return commitSha;
}

const commentsByStream = new Map<string, CodeComment[]>();
export function mockComments(streamId: string): CodeComment[] {
  let comments = commentsByStream.get(streamId);
  if (comments === undefined) {
    comments = [];
    commentsByStream.set(streamId, comments);
  }
  return comments;
}
export function findMockComment(id: string): { streamId: string; comment: CodeComment } | null {
  for (const [streamId, comments] of commentsByStream) {
    const comment = comments.find((c) => c.id === id);
    if (comment) return { streamId, comment };
  }
  return null;
}

const reviewsByStream = new Map<string, CodeReview[]>();
export function mockReviews(streamId: string): CodeReview[] {
  return reviewsByStream.get(streamId) ?? [];
}
export function addMockReview(streamId: string, review: CodeReview) {
  reviewsByStream.set(streamId, [...mockReviews(streamId), review]);
}

/** Fixed presentation examples. The preview does not run the review agent. */
export function seedMockReview(streamId: string, sessionId: string) {
  const now = Date.now();
  const id = crypto.randomUUID();
  const commentId = crypto.randomUUID();
  const review: CodeReview = {
    id,
    sessionId,
    turnId: "preview-review",
    snapshot: sha,
    head: sha,
    status: "completed",
    reviewedFiles: ["src/checkout.ts", "src/checkout.test.ts"],
    kind: "review",
    commentIds: [],
    previousReviewId: null,
    verifiedCommentIds: [],
    findingCount: 1,
    detail: null,
    createdAt: now - 1000,
    finishedAt: now,
    commentsClearedAt: null,
  };
  reviewsByStream.set(streamId, [
    {
      ...review,
      id: crypto.randomUUID(),
      turnId: "preview-incomplete",
      status: "incomplete",
      reviewedFiles: [],
      findingCount: 0,
      detail: "The agent finished without reporting review completion.",
      createdAt: now - 3000,
      finishedAt: now - 2000,
    },
    review,
    {
      ...review,
      id: crypto.randomUUID(),
      kind: "address",
      commentIds: [commentId],
      turnId: "preview-fix",
      status: "incomplete",
      findingCount: 0,
      reviewedFiles: [],
      detail: "The agent stopped with selected comments still open.",
      createdAt: now + 1,
      finishedAt: now + 2,
    },
    {
      ...review,
      id: crypto.randomUUID(),
      previousReviewId: id,
      commentIds: [commentId],
      turnId: "preview-rereview",
      status: "incomplete",
      findingCount: 0,
      snapshot: "b".repeat(40),
      detail: "The agent stopped before verifying every earlier comment.",
      createdAt: now + 3,
      finishedAt: now + 4,
    },
  ]);
  mockComments(streamId).push({
    id: commentId,
    path: "src/checkout.ts",
    side: "new",
    line: 12,
    lineText: "  validate(order);",
    anchor: null,
    author: { type: "agent", sessionId },
    severity: "blocking",
    reviewId: id,
    body: "Validate the currency before building the payment request, so an invalid currency cannot reach the provider.",
    edited: false,
    status: "open",
    resolvedBy: null,
    fixingBy: null,
    createdAt: now - 1000,
    replies: [],
    github: null,
  });
}
