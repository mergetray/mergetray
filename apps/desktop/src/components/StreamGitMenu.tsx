import { useState } from "react";

import { backend } from "../api";
import { useMergeMethods } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { EnvironmentInspection } from "../bindings/EnvironmentInspection";
import type { StreamDetail } from "../bindings/StreamDetail";
import { mergeButtonState } from "../lib/mergeButton";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import { Button } from "./Button";
import { BranchIcon, PullRequestIcon } from "./Icons";
import { Menu, type MenuEntry } from "./Menu";
import { Modal } from "./Modal";
import { RequestReviewDialog } from "./RequestReviewDialog";
import type { StreamActionDispatch } from "./StreamHeaderActions";

/**
 * Ambient Git and GitHub operations (commit, create/update PR, ready for
 * review, request review, merge, open on GitHub), tucked beside Snooze /
 * Archive so they don't compete with workflow actions in the header.
 */
export function StreamGitMenu({
  detail,
  inspection,
  dispatch,
  onCommit,
  onCreatePullRequest,
  onUpdatePullRequest,
}: {
  detail: StreamDetail;
  inspection: EnvironmentInspection | null | undefined;
  dispatch: StreamActionDispatch;
  onCommit: () => void;
  onCreatePullRequest: () => void;
  onUpdatePullRequest: () => void;
}) {
  const streamId = detail.summary.stream.id;
  const pr = detail.pullRequest?.snapshot ?? null;
  const repo = detail.repository?.repository ?? null;
  const envReady = detail.environment?.health.state === "ready";
  const dirty = (inspection?.changedPaths ?? 0) > 0;
  const ahead = (inspection?.unpushedCommits ?? 0) > 0;
  const [requestingReview, setRequestingReview] = useState(false);
  const [confirmMerge, setConfirmMerge] = useState<{
    action: Extract<Action, { type: "merge_pull_request" }>;
    caution: string;
  } | null>(null);

  const readinessMerge =
    detail.summary.readiness.fromStream === null
      ? detail.summary.readiness.actions.find(
          (step) =>
            step.action.kind === "run_action" && step.action.action.type === "merge_pull_request",
        )
      : undefined;
  const mergeAction =
    readinessMerge?.action.kind === "run_action" &&
    readinessMerge.action.action.type === "merge_pull_request"
      ? readinessMerge.action.action
      : pr !== null && pr.state === "open" && pr.viewerIsAuthor
        ? ({
            type: "merge_pull_request",
            streamId,
            method: null,
            leaveLocalWork: false,
            whenReady: pr.checks.state === "pending" && pr.autoMerge,
          } satisfies Extract<Action, { type: "merge_pull_request" }>)
        : null;
  const methods = useMergeMethods(streamId, mergeAction !== null);
  const mergeState =
    mergeAction !== null
      ? mergeButtonState(mergeAction.whenReady, methods.data, pr?.mergeQueueEnabled ?? false)
      : null;

  const items: MenuEntry[] = [];

  if (envReady && dirty) {
    items.push({
      label: "Commit changes",
      onSelect: onCommit,
    });
  }

  if (pr === null && repo?.repo != null && envReady) {
    items.push({
      label: "Create pull request",
      onSelect: onCreatePullRequest,
    });
  }

  if (pr !== null && pr.state === "open" && pr.viewerIsAuthor) {
    if (envReady && (dirty || ahead)) {
      items.push({
        label: "Update pull request",
        description: dirty ? "Commit and push local changes" : "Push unpushed commits",
        onSelect: onUpdatePullRequest,
      });
    }
    if (pr.isDraft) {
      items.push({
        label: "Ready for review",
        onSelect: () => {
          dispatch.mutate({ type: "mark_pull_request_ready", streamId });
        },
      });
    }
    items.push({
      label: "Request review",
      onSelect: () => {
        setRequestingReview(true);
      },
    });
    if (mergeAction !== null && mergeState !== null) {
      const mergeUnavailable =
        readinessMerge?.unavailable ??
        (pr.isDraft
          ? "Mark ready for review before merging."
          : pr.mergeable === "conflicting"
            ? "Resolve merge conflicts first."
            : pr.checks.state === "failing"
              ? "Checks are failing."
              : null);
      const mergeCaution =
        readinessMerge?.caution ??
        (dirty || ahead ? `#${String(pr.number)} doesn't have your local changes.` : null);
      items.push({
        label: mergeState.label,
        ...(mergeUnavailable !== null
          ? { description: mergeUnavailable, disabled: true }
          : mergeState.waiting
            ? { disabled: true }
            : {}),
        onSelect: () => {
          if (mergeCaution !== null) {
            setConfirmMerge({ action: mergeAction, caution: mergeCaution });
          } else {
            dispatch.mutate(mergeAction);
          }
        },
      });
    }
  }

  if (pr !== null) {
    items.push({
      label: `Open #${String(pr.number)} on GitHub`,
      onSelect: () => {
        void backend.openUrl(pr.url);
      },
    });
  }

  if (items.length === 0) return null;

  return (
    <>
      <Menu
        label={pr !== null ? `PR #${String(pr.number)}` : "Git"}
        title={pr !== null ? `Git and pull request #${String(pr.number)}` : "Git and pull request"}
        icon={pr !== null ? <PullRequestIcon /> : <BranchIcon />}
        variant={WEBSITE_DEMO ? "ghost" : "outline"}
        size="standard"
        align="end"
        disabled={dispatch.isPending}
        items={items}
      />
      {requestingReview && pr !== null && (
        <RequestReviewDialog
          streamId={streamId}
          number={pr.number}
          onClose={() => {
            setRequestingReview(false);
          }}
        />
      )}
      {confirmMerge !== null && (
        <Modal
          open
          title="Merge without your local changes?"
          onClose={() => {
            setConfirmMerge(null);
          }}
          footer={
            <>
              <Button
                onClick={() => {
                  setConfirmMerge(null);
                }}
              >
                Cancel
              </Button>
              <Button
                onClick={() => {
                  setConfirmMerge(null);
                  onUpdatePullRequest();
                }}
              >
                Update PR first
              </Button>
              <Button
                variant="solid"
                className="button-primary"
                onClick={() => {
                  const chosen = confirmMerge.action;
                  setConfirmMerge(null);
                  dispatch.mutate({ ...chosen, leaveLocalWork: true });
                }}
              >
                Merge without them
              </Button>
            </>
          }
        >
          <p>{confirmMerge.caution}</p>
        </Modal>
      )}
    </>
  );
}
