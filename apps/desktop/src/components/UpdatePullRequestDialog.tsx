import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useStreamCode } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { draftCommit } from "../lib/commitMessage";
import { sourceFacts } from "../lib/sources";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { Spinner } from "./Spinner";

/**
 * Bring the stream's pull request up to date with its worktree: commit every
 * uncommitted file with the message here, then push. With everything already
 * committed, it only pushes.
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
  const files = code.data?.files ?? [];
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
      },
      { onSuccess: onClose },
    );
  };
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
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        </div>
      )}
    </Modal>
  );
}
