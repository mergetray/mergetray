import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { CodeComment } from "../bindings/CodeComment";
import type { CodeReview } from "../bindings/CodeReview";
import { CommentRow, commentRounds } from "./ReviewCard";

const review: CodeReview = {
  id: "review",
  sessionId: "reviewer",
  turnId: "first",
  kind: "review",
  status: "completed",
  commentIds: [],
  previousReviewId: null,
  verifiedCommentIds: [],
  snapshot: "tree",
  head: "head",
  reviewedFiles: ["src/a.ts"],
  findingCount: 2,
  detail: null,
  createdAt: 1,
  finishedAt: 2,
  commentsClearedAt: null,
};
const finding: CodeComment = {
  id: "finding",
  reviewId: "review",
  author: { type: "agent", sessionId: "reviewer" },
  path: "src/streams/queue.ts",
  side: "new",
  line: 19,
  lineText: "line",
  anchor: 20,
  body: "flush() can wedge the queue",
  severity: "blocking",
  status: "open",
  resolvedBy: null,
  fixingBy: null,
  edited: false,
  createdAt: 1,
  replies: [],
  github: null,
};
const nit: CodeComment = { ...finding, id: "nit", severity: "nit", body: "Rename the metric" };

it("groups the stream's comments by review round, newest round first", () => {
  const first = { ...review, id: "first", createdAt: 10 };
  const clean = { ...review, id: "clean", previousReviewId: "first", createdAt: 20 };
  const third = { ...review, id: "third", previousReviewId: "clean", createdAt: 30 };
  const address = { ...review, id: "fix", kind: "address" as const, createdAt: 25 };
  const old = { ...finding, id: "old", reviewId: "first", status: "resolved" as const };
  const oldNit = { ...nit, id: "old-nit", reviewId: "first" };
  const fresh = { ...finding, id: "fresh", reviewId: "third", severity: "nit" as const };
  const mine = {
    ...finding,
    id: "mine",
    reviewId: null,
    severity: null,
    author: { type: "person" as const },
    createdAt: 15,
  };
  const rounds = commentRounds({
    reviews: [first, clean, address, third],
    files: [{ comments: [old, fresh, mine] }],
    unlistedComments: [oldNit],
  });
  expect(rounds.map((round) => [round.key, round.title, round.at])).toEqual([
    ["third", "Review 3", 30],
    ["other", "Your comments", 15],
    ["first", "Review 1", 10],
  ]);
  // Open comments lead within a round.
  expect(rounds[2]?.comments.map((c) => c.id)).toEqual(["old-nit", "old"]);
  expect(rounds.map((round) => round.open)).toEqual([1, 1, 1]);
  // Agent comments outside any round are grouped apart from the people's.
  const stray = { ...finding, id: "stray", reviewId: "gone" };
  expect(
    commentRounds({ reviews: [], files: [{ comments: [stray, mine] }], unlistedComments: [] }).map(
      (round) => round.title,
    ),
  ).toEqual(["Other comments"]);
});

it("groups GitHub pull request comments into their own Pull request round", () => {
  const ghComment: CodeComment = {
    ...finding,
    id: "gh-1",
    reviewId: null,
    severity: null,
    author: { type: "github", login: "mona", isBot: false },
    createdAt: 25,
    github: {
      threadId: "PRRT_1",
      pendingStatus: null,
      url: "https://github.com/acme/widgets/pull/1#r1",
      resolved: false,
      outdated: false,
      pendingSync: false,
    },
  };
  const mine: CodeComment = {
    ...finding,
    id: "mine",
    reviewId: null,
    severity: null,
    author: { type: "person" },
    createdAt: 15,
  };
  const rounds = commentRounds({
    reviews: [],
    files: [{ comments: [ghComment, mine] }],
    unlistedComments: [],
  });
  expect(rounds.map((round) => [round.key, round.title])).toEqual([
    ["github", "Pull request"],
    ["other", "Your comments"],
  ]);
});

it("renders cleaned plain text in CommentRow for CodeRabbit GitHub comments", () => {
  const ghComment: CodeComment = {
    ...finding,
    id: "cr-row",
    reviewId: null,
    severity: null,
    author: { type: "github", login: "coderabbitai", isBot: true },
    body: [
      "<!-- coderabbit-ai-generated:v1 -->",
      "",
      '**<picture><img src="https://example.com/icon.svg" alt=""></picture> Minor**',
      "",
      "Return `scan_after`.",
      "",
      "<!-- This is an auto-generated comment by CodeRabbit -->",
    ].join("\n"),
  };
  const markup = renderToStaticMarkup(
    <CommentRow comment={ghComment} onShowComment={() => undefined} />,
  );
  expect(markup).not.toContain("&lt;!--");
  expect(markup).not.toContain("coderabbit-ai-generated");
  expect(markup).not.toContain("picture");
  expect(markup).toContain("Minor");
  expect(markup).toContain("Return scan_after.");
});
