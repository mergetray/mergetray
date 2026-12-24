import { useState } from "react";

import { useMergeMethods } from "../api/queries";

import type { Action } from "../bindings/Action";
import { mergeButtonState } from "../lib/mergeButton";
import { Button } from "./Button";
import { ChevronIcon } from "./Icons";
import { Menu } from "./Menu";
import { Modal } from "./Modal";

export type MergeAction = Extract<Action, { type: "merge_pull_request" }>;

/**
 * Merge, with the repository's preferred method on the button. When the
 * repository allows several, a menu beside it merges with another one, which
 * then becomes the preferred method there. While checks run, it's Merge when
 * ready (see `mergeButtonState`).
 */
export function MergeButton({
  action,
  primary = false,
  mergeQueue = false,
  disabled,
  title,
  loading,
  caution = null,
  onUpdatePullRequest,
  onMerge,
}: {
  action: MergeAction;
  /** The recommended next step, drawn solid. */
  primary?: boolean;
  /** Whether the pull request's base branch has a merge queue enabled. */
  mergeQueue?: boolean;
  disabled: boolean;
  /** Why it's disabled, when it is. */
  title?: string;
  loading: boolean;
  /** Warning when local work would be left behind; prompts before merging. */
  caution?: string | null;
  /** Opens Update PR from the local-work confirmation dialog. */
  onUpdatePullRequest?: () => void;
  onMerge: (action: MergeAction) => void;
}) {
  const [confirming, setConfirming] = useState<MergeAction | null>(null);
  const methods = useMergeMethods(action.streamId);
  const state = mergeButtonState(action.whenReady, methods.data, mergeQueue);
  const hint = title ?? state.hint;
  const merge = (chosen: MergeAction) => {
    if (caution === null) onMerge(chosen);
    else setConfirming(chosen);
  };
  return (
    <>
      <span className="merge-button">
        <Button
          variant={primary ? "solid" : "outline"}
          size="standard"
          disabled={disabled || state.waiting}
          loading={loading}
          {...(hint === null ? {} : { title: hint })}
          onClick={() => {
            merge(action);
          }}
        >
          {state.label}
        </Button>
        {state.others.length > 0 && (
          <Menu
            label="Merge another way"
            title="Merge another way"
            icon={<ChevronIcon className="rotate-90" />}
            align="end"
            variant={primary ? "solid" : "outline"}
            disabled={disabled || loading || state.waiting}
            items={state.others.map(({ method, label }) => ({
              label,
              onSelect: () => {
                merge({ ...action, method });
              },
            }))}
          />
        )}
      </span>
      {confirming !== null && caution !== null && (
        <MergeCautionModal
          caution={caution}
          onCancel={() => {
            setConfirming(null);
          }}
          onMerge={() => {
            onMerge({ ...confirming, leaveLocalWork: true });
            setConfirming(null);
          }}
          {...(onUpdatePullRequest === undefined
            ? {}
            : {
                onUpdatePullRequest: () => {
                  setConfirming(null);
                  onUpdatePullRequest();
                },
              })}
        />
      )}
    </>
  );
}

/** Asks before merging what's on GitHub while local work isn't in the PR. */
export function MergeCautionModal({
  caution,
  onCancel,
  onMerge,
  onUpdatePullRequest,
}: {
  caution: string;
  onCancel: () => void;
  onMerge: () => void;
  onUpdatePullRequest?: () => void;
}) {
  return (
    <Modal
      open
      title="Merge without your local changes?"
      onClose={onCancel}
      footer={
        <>
          <Button onClick={onCancel}>Cancel</Button>
          <Button onClick={onMerge}>Merge without them</Button>
          {onUpdatePullRequest !== undefined && (
            <Button variant="solid" className="button-primary" onClick={onUpdatePullRequest}>
              Update PR
            </Button>
          )}
        </>
      }
    >
      <p className="code-head-meta">
        {caution} Merging now merges what's on GitHub; your changes stay only in this worktree.
      </p>
    </Modal>
  );
}
