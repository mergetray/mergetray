import { useState } from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useSettings } from "../api/queries";
import type { CommentChange } from "../bindings/CommentChange";
import type { CommentState } from "../bindings/CommentState";
import type { IssueComment } from "../bindings/IssueComment";
import type { IssueRef } from "../bindings/IssueRef";
import type { SessionId } from "../bindings/SessionId";
import type { StreamLink } from "../bindings/StreamLink";
import { absoluteDate, relativeTime } from "../lib/format";
import { Badge, type BadgeTone } from "./Badge";
import { ErrorNotice } from "./ErrorNotice";
import { snoozeItems } from "./AttentionMenu";
import { Menu } from "./Menu";

/** A comment on a linked GitHub issue, as one timeline entry. */
export interface IssueCommentEntry {
  link: StreamLink;
  issue: IssueRef;
  comment: IssueComment & { id: string };
  /** Every comment on the same issue, to tell whether the person replied. */
  thread: IssueComment[];
  state: CommentState | undefined;
  at: number;
}

/** Comments posted on a stream's linked GitHub issues after the issue was
 *  linked, with their state. Earlier ones were part of the context the stream
 *  started from, so they stay with the intent rather than in the history. */
export function commentEntries(links: StreamLink[], states: CommentState[]): IssueCommentEntry[] {
  return links.flatMap((link) => {
    if (link.source.kind !== "github_issue") return [];
    const { issue, snapshot } = link.source;
    return snapshot.comments.flatMap((comment) => {
      const at = Date.parse(comment.createdAt);
      const id = comment.id;
      if (id === null || Number.isNaN(at) || at <= link.createdAt) return [];
      return [
        {
          link,
          issue,
          comment: { ...comment, id },
          thread: snapshot.comments,
          state: states.find((state) => state.linkId === link.id && state.commentId === id),
          at,
        },
      ];
    });
  });
}

type Status = "yours" | "replied" | "done" | "snoozed" | "viewed" | "new";

function statusOf(entry: IssueCommentEntry, now: number): Status {
  const { comment, thread, state } = entry;
  if (comment.viewerDidAuthor) return "yours";
  const replied = thread.some(
    (other) => other.viewerDidAuthor && Date.parse(other.createdAt) > entry.at,
  );
  if (replied) return "replied";
  if (state?.doneAt != null) return "done";
  if (state?.snoozed === true) {
    const awake =
      state.snoozedUntil === null
        ? thread.some(
            (other) =>
              !other.viewerDidAuthor &&
              Date.parse(other.createdAt) > Math.max(entry.at, state.snoozedAt ?? entry.at),
          )
        : state.snoozedUntil <= now;
    if (!awake) return "snoozed";
  }
  if (state?.viewedAt != null) return "viewed";
  return "new";
}

const STATUS: Record<Exclude<Status, "yours">, [string, BadgeTone]> = {
  new: ["New", "accent"],
  viewed: ["Viewed", "muted"],
  snoozed: ["Snoozed", "muted"],
  done: ["Done", "success"],
  replied: ["Replied", "success"],
};

export function CommentEntry({
  entry,
  onOpenSession,
}: {
  entry: IssueCommentEntry;
  /** Opens the session once the core starts one for this comment. */
  onOpenSession?: (id: SessionId) => void;
}) {
  const [open, setOpen] = useState(false);
  const dispatch = useDispatch();
  const settings = useSettings();
  const { comment, issue, link, state } = entry;
  const [now] = useState(() => Date.now());
  const status = statusOf(entry, now);
  const author = comment.author ?? "ghost";

  const set = (change: CommentChange) => {
    dispatch.mutate({
      type: "set_comment_state",
      streamId: link.streamId,
      linkId: link.id,
      commentId: comment.id,
      change,
    });
  };
  const markViewed = () => {
    if (state?.viewedAt == null) set({ state: "viewed" });
  };

  const snooze = snoozeItems(
    settings.data?.snoozeMorningHour ?? 8,
    (until) => {
      set({ state: "snoozed", until });
    },
    "Until a newer comment",
  );

  const quiet = status === "snoozed" || status === "done" || status === "replied";
  return (
    <li
      id={`comment-${entry.link.id}-${entry.comment.id}`}
      className={quiet ? "action-item comment-quiet" : "action-item"}
    >
      <div className="action-summary">
        <span className="actor actor-github">github</span>
        <span className="action-label">
          {status === "yours" ? (
            "You commented"
          ) : (
            <>
              <strong>@{author}</strong> commented
            </>
          )}{" "}
          on #{issue.number}
        </span>
        {status !== "yours" && (
          <Badge tone={STATUS[status][1]}>
            {status === "snoozed" && state?.snoozedUntil != null
              ? `Snoozed until ${absoluteDate(state.snoozedUntil)}`
              : STATUS[status][0]}
          </Badge>
        )}
        <span className="text-[var(--text-muted)] action-time" title={absoluteDate(entry.at)}>
          {relativeTime(entry.at)}
        </span>
      </div>
      <div className="comment-actions">
        <button
          type="button"
          className="comment-action"
          aria-expanded={open}
          onClick={() => {
            setOpen(!open);
            if (!open) markViewed();
          }}
        >
          {open ? "Hide" : "View"}
        </button>
        {status !== "yours" && (
          <>
            {comment.url !== null && (
              <button
                type="button"
                className="comment-action"
                title="Reply on GitHub; it shows as Replied once your comment appears"
                onClick={() => {
                  markViewed();
                  if (comment.url !== null) void backend.openUrl(comment.url);
                }}
              >
                Reply
              </button>
            )}
            {status === "snoozed" || status === "done" ? (
              <button
                type="button"
                className="comment-action"
                onClick={() => {
                  set({ state: "active" });
                }}
              >
                {status === "done" ? "Reopen" : "Wake"}
              </button>
            ) : (
              status !== "replied" && (
                <>
                  <Menu label="Snooze" items={snooze} variant="ghost" size="compact" />
                  <button
                    type="button"
                    className="comment-action"
                    onClick={() => {
                      set({ state: "done" });
                    }}
                  >
                    Mark done
                  </button>
                </>
              )
            )}
            <button
              type="button"
              className="comment-action"
              disabled={dispatch.isPending}
              onClick={() => {
                markViewed();
                dispatch.mutate(
                  {
                    type: "respond_to_issue_comment",
                    streamId: link.streamId,
                    linkId: link.id,
                    commentId: comment.id,
                  },
                  {
                    onSuccess: (outcome) => {
                      if (outcome.type === "session_started") onOpenSession?.(outcome.session.id);
                    },
                  },
                );
              }}
            >
              Start a session
            </button>
          </>
        )}
      </div>
      {open && <div className="intent-bubble comment-body">{comment.body}</div>}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </li>
  );
}
