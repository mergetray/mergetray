import { useState } from "react";
import type { CodeComment } from "../bindings/CodeComment";
import type { CodeReview } from "../bindings/CodeReview";
import type { StreamCode } from "../bindings/StreamCode";
import { COMMENT_SEVERITY } from "../lib/commentSeverity";
import { githubMarkdown } from "../lib/githubMarkdown";
import { plainText } from "../lib/markdown";

import { ReviewCommentIcon } from "./Icons";

/**
 * The comments a review round is about, as shown in the session: a review's
 * own findings (a re-review's are only the new ones), or the comments an
 * addressing run was asked to fix.
 */
function reviewComments(review: CodeReview, comments: CodeComment[]): CodeComment[] {
  if (review.kind === "address")
    return review.commentIds.flatMap((id) => comments.filter((comment) => comment.id === id));
  return comments
    .filter((comment) => comment.reviewId === review.id)
    .sort((a, b) => a.createdAt - b.createdAt);
}

/** Whether a round has anything to show at the end of its turn. */
export function showsReviewCard(review: CodeReview, comments: CodeComment[]): boolean {
  if (review.commentsClearedAt !== null) return review.kind === "review";
  if (review.status === "incomplete" || review.status === "failed") return true;
  if (review.kind === "review" && review.status === "running") return false;
  return reviewComments(review, comments).length > 0;
}

const SEVERITY_ORDER = { blocking: 0, suggestion: 1, nit: 2 } as const;

/**
 * Every comment on the stream, whichever session wrote or fixed it: open
 * ones first, the most severe at the top, then the addressed ones.
 */
function collectedComments(
  code: Pick<StreamCode, "unlistedComments"> & { files: { comments: CodeComment[] }[] },
): CodeComment[] {
  const rank = (comment: CodeComment) =>
    comment.status === "open"
      ? comment.severity === null
        ? 3
        : SEVERITY_ORDER[comment.severity]
      : 4;
  return [...code.files.flatMap((file) => file.comments), ...code.unlistedComments].sort(
    (a, b) => rank(a) - rank(b) || a.createdAt - b.createdAt,
  );
}

/** The key of the group holding comments no review round wrote. */
export const OTHER_ROUND = "other";

/** A review round's comments, or the comments no round wrote. */
export interface CommentRound {
  key: string;
  title: string;
  /** When the round ran, or the latest comment outside a round. */
  at: number;
  comments: CodeComment[];
  open: number;
}

/**
 * The stream's comments grouped by the review round that wrote them, newest
 * round first, numbered in the order the rounds ran. Comments from no round
 * (people's, or a round that's gone) form one group of their own.
 */
export function commentRounds(
  code: Pick<StreamCode, "reviews" | "unlistedComments"> & {
    files: { comments: CodeComment[] }[];
  },
): CommentRound[] {
  const comments = collectedComments(code);
  const reviews = code.reviews
    .filter((review) => review.kind === "review")
    .sort((a, b) => a.createdAt - b.createdAt);
  const round = (key: string, title: string, at: number, list: CodeComment[]): CommentRound => ({
    key,
    title,
    at,
    comments: list,
    open: list.filter((comment) => comment.status === "open").length,
  });
  const rounds = reviews.map((review, index) =>
    round(
      review.id,
      `Review ${String(index + 1)}`,
      review.createdAt,
      comments.filter((comment) => comment.reviewId === review.id),
    ),
  );
  const ids = new Set(reviews.map((review) => review.id));
  const ungrouped = comments.filter(
    (comment) => comment.reviewId === null || !ids.has(comment.reviewId),
  );
  const github = ungrouped.filter((comment) => comment.github !== null);
  const other = ungrouped.filter((comment) => comment.github === null);
  if (github.length > 0)
    rounds.push(
      round(
        "github",
        "Pull request",
        Math.max(...github.map((comment) => comment.createdAt)),
        github,
      ),
    );
  if (other.length > 0)
    rounds.push(
      round(
        OTHER_ROUND,
        other.every((comment) => comment.author.type === "person")
          ? "Your comments"
          : "Other comments",
        Math.max(...other.map((comment) => comment.createdAt)),
        other,
      ),
    );
  return rounds.filter((r) => r.comments.length > 0).sort((a, b) => b.at - a.at);
}

const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

const plural = (count: number, word: string) => `${String(count)} ${word}${count === 1 ? "" : "s"}`;

/**
 * A review round's comments in the session: each one's severity, place,
 * and where it stands, linking to its thread in the diff.
 */
export function ReviewCard({
  review,
  comments,
  onShowComment,
}: {
  review: CodeReview;
  comments: CodeComment[];
  onShowComment: (id: string) => void;
}) {
  const cleared = review.commentsClearedAt !== null;
  const list = cleared ? [] : reviewComments(review, comments);
  const open = list.filter((comment) => comment.status === "open").length;
  const blocking = list.filter(
    (comment) => comment.status === "open" && comment.severity === "blocking",
  ).length;
  const title = list.some((comment) => comment.author.type === "person")
    ? "Review comments"
    : "Agent review";
  const summary = cleared
    ? "comments cleared"
    : list.length === 0
      ? null
      : [
          plural(list.length, "comment"),
          open > 0 ? `${String(open)} open` : "all addressed",
          blocking > 0 ? `${String(blocking)} blocking` : null,
        ]
          .filter((part) => part !== null)
          .join(" · ");
  const stopped =
    review.status === "incomplete" || review.status === "failed"
      ? (review.detail ??
        (review.kind === "address" ? "Addressing stopped." : "The review didn’t finish."))
      : null;
  return (
    <section
      className={review.kind === "address" ? "rc-card rc-attached" : "rc-card"}
      aria-label={title}
    >
      <header className="rc-h">
        <ReviewCommentIcon />
        <b>{title}</b>
        {summary !== null && <span className="rc-meta">{summary}</span>}
      </header>
      {stopped !== null && <p className="rc-note">{stopped}</p>}
      {list.length > 0 && (
        <ol className="rc-list">
          {list.map((comment) => (
            <CommentRow key={comment.id} comment={comment} onShowComment={onShowComment} />
          ))}
        </ol>
      )}
    </section>
  );
}

/** One comment: its severity, place, text and where it stands; opens its thread in Code. */
export function CommentRow({
  comment,
  onShowComment,
  tabIndex,
}: {
  comment: CodeComment;
  onShowComment: (id: string) => void;
  tabIndex?: number | undefined;
}) {
  const done = comment.status !== "open";
  const summary = plainText(githubMarkdown(comment.body)).replace(/\s+/g, " ").trim();
  // A comment posted just now eases in, rather than popping into the list.
  const [arriving] = useState(() => Date.now() - comment.createdAt < 4000);
  return (
    <li className={["rc-row", done ? "done" : "", arriving ? "rc-arriving" : ""].join(" ")}>
      <button
        type="button"
        className="rc-link"
        title="Show in Code"
        tabIndex={tabIndex}
        onClick={() => {
          onShowComment(comment.id);
        }}
      >
        {comment.severity !== null && (
          <span className={`ct-sev ct-sev-${comment.severity}`}>
            {COMMENT_SEVERITY[comment.severity]}
          </span>
        )}
        <span
          className="rc-loc"
          title={`${comment.path}:${String(comment.anchor ?? comment.line)}`}
        >
          {fileName(comment.path)}:{comment.anchor ?? comment.line}
        </span>
        <span className="rc-body" title={summary}>
          {summary}
        </span>
        {comment.replies.length > 0 && (
          <span className="rc-rep" title={plural(comment.replies.length, "reply")}>
            {comment.replies.length} ↩
          </span>
        )}
      </button>
      {/* Its state cross-fades when it changes (Open, Fixing, Fixed). */}
      <span key={`${comment.status}-${String(comment.fixingBy !== null)}`} className="rc-state">
        <CommentState comment={comment} />
      </span>
    </li>
  );
}

function CommentState({ comment }: { comment: CodeComment }) {
  if (comment.status === "resolved")
    return (
      <span className="rc-st ok">
        ✓ {comment.resolvedBy?.type === "person" ? "Resolved" : "Fixed"}
      </span>
    );
  if (comment.status === "wont_fix") return <span className="rc-st">Won’t fix</span>;
  if (comment.fixingBy !== null)
    return (
      <span className="rc-st live">
        <span className="working-dot" />
        Fixing
      </span>
    );
  return <span className="rc-st">Open</span>;
}
