import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import { Checkbox } from "./Checkbox";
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
 * Commit some of the stream's uncommitted files. The message is drafted from
 * the files you pick, until you edit it; files you leave out stay uncommitted.
 * From the Staged lens it commits what's staged, as staged: no picking, and
 * unstaged edits stay out. With `mergeInto`, it commits every file and then
 * merges into that main branch, as one action.
 */
export function CommitDialog({
  detail,
  staged,
  mergeInto = null,
  onClose,
}: {
  detail: StreamDetail;
  staged: boolean;
  /** The main branch to merge into once it's committed, without a GitHub remote. */
  mergeInto?: string | null;
  onClose: () => void;
}) {
  const { stream } = detail.summary;
  const code = useStreamCode(stream.id, { type: staged ? "staged" : "uncommitted" });
  const dispatch = useDispatch();
  const [excluded, setExcluded] = useState<ReadonlySet<string>>(new Set());
  const [edited, setEdited] = useState<{ title: string; body: string } | null>(null);
  const files = code.data?.files ?? [];
  // Merging takes everything: what's left out would still be unmerged.
  const everything = staged || mergeInto !== null;
  const picked = everything ? files : files.filter((file) => !excluded.has(file.path));
  const issue = detail.links[0] ? sourceFacts(detail.links[0].source).reference : null;
  const message =
    edited ??
    draftCommit({
      streamTitle: stream.title,
      files: picked,
      issue,
      firstCommit: (code.data?.commits.length ?? 0) === 0,
    });
  const canCommit =
    !dispatch.isPending &&
    !code.isError &&
    !code.isFetching &&
    picked.length > 0 &&
    !picked.some((file) => file.conflicted) &&
    message.title.trim() !== "";
  const commit = () => {
    if (!canCommit) return;
    const paths = picked.map((file) => file.path);
    dispatch.mutate(
      mergeInto === null
        ? {
            type: "commit_changes",
            streamId: stream.id,
            paths,
            title: message.title,
            body: message.body,
            staged,
          }
        : {
            type: "commit_and_merge_into_base",
            streamId: stream.id,
            paths,
            title: message.title,
            body: message.body,
          },
      {
        onSuccess: onClose,
      },
    );
  };
  return (
    <Modal
      open
      title={
        mergeInto !== null
          ? `Commit and merge into ${mergeInto}`
          : staged
            ? "Commit staged changes"
            : "Commit changes"
      }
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
            disabled={!canCommit}
            onClick={commit}
          >
            {mergeInto !== null
              ? dispatch.isPending
                ? "Merging…"
                : "Commit and merge"
              : dispatch.isPending
                ? "Committing…"
                : picked.length < files.length
                  ? `Commit ${String(picked.length)} of ${String(files.length)}`
                  : "Commit"}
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
            {mergeInto !== null
              ? `Commit every change, then merge the stream's branch into ${mergeInto} in the main checkout. MergeTray can't undo the merge.`
              : staged
                ? "Commit the index as staged. Later edits stay uncommitted."
                : "Commit the full working copy of each selected file."}
          </p>
          <ul className="commit-files" aria-label="Files to commit">
            {files.map((file) => (
              <li key={file.path}>
                <label>
                  {!everything && (
                    <Checkbox
                      hideLabel
                      label={file.path}
                      disabled={dispatch.isPending}
                      checked={!excluded.has(file.path)}
                      onChange={(checked) => {
                        const next = new Set(excluded);
                        if (checked) next.delete(file.path);
                        else next.add(file.path);
                        setExcluded(next);
                      }}
                    />
                  )}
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
                    {file.deletions > 0 && <span className="diff-delete">−{file.deletions}</span>}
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
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        </div>
      )}
    </Modal>
  );
}
