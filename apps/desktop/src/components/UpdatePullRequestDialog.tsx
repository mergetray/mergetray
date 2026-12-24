import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useStreamCode } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
import type { CodeComment } from "../bindings/CodeComment";
import type { StreamDetail } from "../bindings/StreamDetail";
import { draftCommit } from "../lib/commitMessage";
import { allComments, missingReasons, postLabel, waitingToPost } from "../lib/reviewReplies";
import { sourceFacts } from "../lib/sources";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { Spinner } from "./Spinner";

function statusLabel(comment: CodeComment): string {
  if (comment.status === "wont_fix") return "Won’t fix";
  if (comment.github?.pendingStatus === "resolve") return "Resolve";
  if (comment.github?.pendingStatus === "reopen") return "Reopen";
  return "Reply";
}

/** What goes to GitHub's review threads. An agent may have written it. */
function RepliesToPost({ comments, note }: { comments: readonly CodeComment[]; note: string }) {
  return (
    <section className="replies-to-post">
      <p className="code-head-meta">{note}</p>
      <ul aria-label="Replies to post">
        {comments.map((comment) => (
          <li key={comment.id}>
            <p className="reply-to-post-head">
              <span
                className={
                  comment.status === "wont_fix" ? "dfile-chip dfile-chip-wont-fix" : "dfile-chip"
                }
              >
                {statusLabel(comment)}
              </span>
              <span className="commit-file-path">
                {comment.path}:{comment.line}
              </span>
            </p>
            <p className="reply-to-post-about">{comment.body}</p>
            {comment.replies
              .filter((reply) => reply.pendingSync)
              .map((reply) => (
                <p key={reply.id} className="reply-to-post-body">
                  {reply.body}
                </p>
              ))}
          </li>
        ))}
      </ul>
    </section>
  );
}

/**
 * Bring the stream's pull request up to date with its worktree: commit every
 * uncommitted file with the message here, then push. With everything already
 * committed, it only pushes. The review replies listed here are posted once
 * the push succeeds; if that fails, the dialog stays to post them again.
 */
export function UpdatePullRequestDialog({
  detail,
  onClose,
}: {
  detail: StreamDetail;
  onClose: () => void;
}) {
  const { stream } = detail.summary;
  const number = detail.pullRequest?.snapshot.number;
  const code = useStreamCode(stream.id, { type: "uncommitted" });
  const dispatch = useDispatch();
  const [edited, setEdited] = useState<{ title: string; body: string } | null>(null);
  const [postError, setPostError] = useState<ApiError | null>(null);
  const files = code.data?.files ?? [];
  const comments = code.data ? allComments(code.data) : [];
  const replies = waitingToPost(comments);
  const noReason = missingReasons(comments);
  const replyCommentIds = replies.map((comment) => comment.id);
  const issue = detail.links[0] ? sourceFacts(detail.links[0].source).reference : null;
  const message =
    edited ??
    draftCommit({
      streamTitle: stream.title,
      files,
      issue,
      firstCommit: (code.data?.commits.length ?? 0) === 0,
    });
  const committing = files.length > 0;
  const canUpdate =
    !dispatch.isPending &&
    !code.isError &&
    !code.isFetching &&
    !files.some((file) => file.conflicted) &&
    (!committing || message.title.trim() !== "");
  const update = () => {
    if (!canUpdate) return;
    dispatch.mutate(
      {
        type: "update_pull_request",
        streamId: stream.id,
        title: committing ? message.title : "",
        body: committing ? message.body : "",
        replyCommentIds,
      },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "pull_request_updated" && outcome.repliesError !== null) {
            setPostError(outcome.repliesError);
          } else {
            onClose();
          }
        },
      },
    );
  };
  if (postError !== null) {
    const error = dispatch.isError ? apiErrorOf(dispatch.error) : postError;
    // Nothing is left to post: the replies went and only the refresh after
    // them failed, or their threads were settled some other way.
    if (replies.length === 0 && !dispatch.isPending) {
      return (
        <Modal
          open
          title="Pushed, with an error"
          onClose={onClose}
          footer={
            <Button variant="solid" className="button-primary" onClick={onClose}>
              Close
            </Button>
          }
        >
          <div className="commit-dialog">
            <p className="code-head-meta">
              Your changes were pushed and no replies are left to post, but something went wrong
              along the way.
            </p>
            <ErrorNotice error={error} />
          </div>
        </Modal>
      );
    }
    return (
      <Modal
        open
        title="Replies weren’t posted"
        busy={dispatch.isPending}
        onClose={onClose}
        footer={
          <>
            <Button disabled={dispatch.isPending} onClick={onClose}>
              Close
            </Button>
            <Button
              loading={dispatch.isPending}
              variant="solid"
              className="button-primary"
              disabled={dispatch.isPending || code.isFetching || replies.length === 0}
              onClick={() => {
                dispatch.mutate(
                  {
                    type: "sync_review_comments_to_github",
                    streamId: stream.id,
                    commentIds: replyCommentIds,
                  },
                  { onSuccess: onClose },
                );
              }}
            >
              {dispatch.isPending ? "Posting…" : postLabel(replies)}
            </Button>
          </>
        }
      >
        <div className="commit-dialog">
          <ErrorNotice error={error} />
          <RepliesToPost
            comments={replies}
            note="Your changes were pushed. These still need posting:"
          />
        </div>
      </Modal>
    );
  }
  return (
    <Modal
      open
      title={number === undefined ? "Update pull request" : `Update #${String(number)}`}
      busy={dispatch.isPending}
      onClose={onClose}
      footer={
        <>
          <Button disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            className="button-primary"
            disabled={!canUpdate}
            onClick={update}
          >
            {dispatch.isPending ? "Updating…" : committing ? "Commit and push" : "Push"}
          </Button>
        </>
      }
    >
      {code.isPending ? (
        <Spinner label="Loading changes" />
      ) : code.isError ? (
        <ErrorNotice error={apiErrorOf(code.error)} />
      ) : (
        <div className="commit-dialog">
          <p className="code-head-meta">
            {committing
              ? `Commit ${files.length === 1 ? "1 file" : `${String(files.length)} files`} and push them to the pull request.`
              : "Push your commits to the pull request."}
          </p>
          {committing && (
            <>
              <ul className="commit-files" aria-label="Files to commit">
                {files.map((file) => (
                  <li key={file.path}>
                    <label>
                      <span className={file.isNew ? "dfile-chip dfile-chip-new" : "dfile-chip"}>
                        {file.isNew ? "NEW" : "MOD"}
                      </span>
                      <span className="commit-file-path">
                        {file.path}
                        {file.conflicted && " · Conflict"}
                      </span>
                      <span className="diff-counts">
                        {(file.additions > 0 || file.deletions === 0) && (
                          <span className="diff-add">+{file.additions}</span>
                        )}
                        {file.deletions > 0 && (
                          <span className="diff-delete">−{file.deletions}</span>
                        )}
                      </span>
                    </label>
                  </li>
                ))}
              </ul>
              <TextInput
                disabled={dispatch.isPending}
                className="commit-title"
                label="Commit title"
                value={message.title}
                onChange={(value) => {
                  setEdited({ ...message, title: value });
                }}
              />
              <TextArea
                disabled={dispatch.isPending}
                className="commit-body"
                label="Commit description"
                placeholder="Description (optional)"
                rows={4}
                value={message.body}
                onChange={(value) => {
                  setEdited({ ...message, body: value });
                }}
              />
            </>
          )}
          {replies.length > 0 && (
            <RepliesToPost comments={replies} note="Then post these from your GitHub account:" />
          )}
          {noReason > 0 && (
            <p className="code-head-meta">
              {noReason === 1
                ? "1 won’t-fix thread needs a reason before it can be posted."
                : `${String(noReason)} won’t-fix threads need a reason before they can be posted.`}
            </p>
          )}
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        </div>
      )}
    </Modal>
  );
}
