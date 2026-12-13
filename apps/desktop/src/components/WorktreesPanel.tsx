import { useState } from "react";

import { Box } from "./Box";
import { Chip } from "./Chip";
import { apiErrorOf, backend } from "../api";
import { useDispatch, useWorktrees } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import type { WorktreeEntry } from "../bindings/WorktreeEntry";
import type { WorktreeKind } from "../bindings/WorktreeKind";
import { ErrorNotice } from "./ErrorNotice";
import { Button } from "./Button";
import { BranchIcon, FolderIcon } from "./Icons";
import { Modal } from "./Modal";
import { Notice } from "./Notice";

type PendingForceCleanup =
  | { kind: "all"; cleanedBefore: number; entries: WorktreeEntry[] }
  | { kind: "single"; entry: WorktreeEntry };

/** The groups, in the order they're shown, with what each means. */
const GROUPS: { kind: WorktreeKind; title: string; note: string }[] = [
  {
    kind: "finished",
    title: "Finished",
    note: "Their streams are done, or their pull requests merged or closed. Cleaning up keeps the branch.",
  },
  {
    kind: "orphaned",
    title: "Orphaned",
    note: "In MergeTray's folder, but no stream uses them. Removing keeps the branch.",
  },
  {
    kind: "missing",
    title: "Folder missing",
    note: "Git still lists these, but their folders are gone.",
  },
  { kind: "in_use", title: "In use", note: "Open streams work in these." },
  {
    kind: "outside",
    title: "Outside MergeTray's folder",
    note: "Yours, or another MergeTray build's. MergeTray never removes these.",
  },
  {
    kind: "unknown_folder",
    title: "Unknown folders",
    note: "In MergeTray's folder, but not a worktree git knows. MergeTray never removes these.",
  },
];

/** Every worktree MergeTray can see, and a safe way to clean up the ones nothing needs.
 *  Shown as a tab in Settings. */
export function WorktreesPanel({ onSelectStream }: { onSelectStream: (id: StreamId) => void }) {
  const worktrees = useWorktrees();
  const dispatch = useDispatch();
  const [pendingForce, setPendingForce] = useState<PendingForceCleanup | null>(null);
  const data = worktrees.data;
  const cleanable =
    data?.entries.filter(
      (entry) =>
        (entry.kind === "finished" || entry.kind === "orphaned" || entry.kind === "missing") &&
        entry.blocker === null,
    ).length ?? 0;
  const forceCleanable = data?.entries.filter((entry) => entry.forceCleanable) ?? [];

  const summaryText = !data
    ? "Looking…"
    : cleanable === 0 && forceCleanable.length === 0
      ? "Nothing to clean up."
      : cleanable > 0 && forceCleanable.length > 0
        ? `${String(cleanable)} can be cleaned up, ${String(forceCleanable.length)} ${forceCleanable.length === 1 ? "more needs" : "more need"} confirmation.`
        : cleanable > 0
          ? `${String(cleanable)} can be cleaned up.`
          : `${String(forceCleanable.length)} can be cleaned up after confirmation.`;

  const handleCleanUpAll = () => {
    if (cleanable === 0) {
      if (forceCleanable.length > 0) {
        setPendingForce({ kind: "all", cleanedBefore: 0, entries: forceCleanable });
      }
      return;
    }
    dispatch.mutate(
      { type: "clean_up_worktrees", force: false },
      {
        onSuccess: (outcome) => {
          const cleanedBefore = outcome.type === "worktrees_cleaned_up" ? outcome.cleaned : 0;
          void worktrees.refetch().then((refreshed) => {
            const remaining = refreshed.data?.entries.filter((entry) => entry.forceCleanable) ?? [];
            if (remaining.length > 0) {
              setPendingForce({ kind: "all", cleanedBefore, entries: remaining });
            }
          });
        },
      },
    );
  };

  return (
    <div className="settings-panel">
      <div className="stream-header">
        <p className="grow text-[var(--text-muted)]">
          {summaryText} MergeTray only removes worktrees in{" "}
          {data ? <span className="mono">{data.root}</span> : "its folder"}, and warns before
          closing terminals or discarding uncommitted changes.
        </p>
        <Button
          variant="outline"
          size="standard"
          disabled={worktrees.isFetching}
          onClick={() => void worktrees.refetch()}
        >
          {worktrees.isFetching ? "Checking…" : "Check again"}
        </Button>
        <Button
          loading={dispatch.isPending && dispatch.variables.type === "clean_up_worktrees"}
          variant="solid"
          size="standard"
          disabled={
            (cleanable === 0 && forceCleanable.length === 0) ||
            worktrees.isFetching ||
            dispatch.isPending
          }
          onClick={handleCleanUpAll}
        >
          {dispatch.isPending ? "Cleaning up…" : "Clean up all"}
        </Button>
      </div>
      {worktrees.isError && <ErrorNotice error={apiErrorOf(worktrees.error)} />}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {data?.problems.map((problem) => (
        <Notice key={problem}>
          <p>{problem}</p>
        </Notice>
      ))}
      {data?.entries.length === 0 && <p className="text-[var(--text-muted)]">No worktrees yet.</p>}
      {data &&
        GROUPS.map((group) => {
          const entries = data.entries.filter((entry) => entry.kind === group.kind);
          if (entries.length === 0) return null;
          return (
            <section key={group.kind} className="section">
              <div className="section-header">
                <h2>
                  {group.title} <Chip>{entries.length}</Chip>
                </h2>
              </div>
              <p className="text-[var(--text-muted)]">{group.note}</p>
              <ul className="worktree-list">
                {entries.map((entry) => (
                  <Box as="li" key={entry.path} className="worktree-row">
                    <WorktreeRow
                      entry={entry}
                      dispatch={dispatch}
                      onSelectStream={onSelectStream}
                      onForceCleanUp={(target) => {
                        setPendingForce({ kind: "single", entry: target });
                      }}
                    />
                  </Box>
                ))}
              </ul>
            </section>
          );
        })}
      {pendingForce !== null && (
        <ForceCleanUpModal
          pendingForce={pendingForce}
          onClose={() => {
            setPendingForce(null);
          }}
        />
      )}
    </div>
  );
}

interface ForceCleanUpModalProps {
  pendingForce: PendingForceCleanup;
  onClose: () => void;
}

function ForceCleanUpModal({ pendingForce, onClose }: ForceCleanUpModalProps) {
  const dispatch = useDispatch();
  const pendingEntries = pendingForce.kind === "all" ? pendingForce.entries : [pendingForce.entry];

  const confirmForce = () => {
    if (pendingForce.kind === "all") {
      dispatch.mutate({ type: "clean_up_worktrees", force: true }, { onSuccess: onClose });
      return;
    }
    const { entry } = pendingForce;
    if (entry.kind === "finished" && entry.stream) {
      dispatch.mutate(
        { type: "retire_environment", streamId: entry.stream.id, force: true },
        { onSuccess: onClose },
      );
    } else if (entry.kind === "orphaned" && entry.repositoryId !== null) {
      dispatch.mutate(
        {
          type: "remove_worktree",
          repositoryId: entry.repositoryId,
          path: entry.path,
          force: true,
        },
        { onSuccess: onClose },
      );
    }
  };

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title={
        pendingForce.kind === "single"
          ? "Clean up this worktree anyway?"
          : "Clean up remaining worktrees?"
      }
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            loading={dispatch.isPending}
            disabled={dispatch.isPending}
            onClick={confirmForce}
          >
            Clean up anyway
          </Button>
        </>
      }
    >
      <p className="m-0 text-[13px] text-[var(--text-muted)]">
        {pendingForce.kind === "all" && pendingForce.cleanedBefore > 0
          ? `Cleaned up ${String(pendingForce.cleanedBefore)} ${pendingForce.cleanedBefore === 1 ? "worktree" : "worktrees"}. ${String(pendingEntries.length)} ${pendingEntries.length === 1 ? "more needs" : "more need"} confirmation:`
          : pendingEntries.length === 1
            ? "This worktree has open terminals or uncommitted changes:"
            : `${String(pendingEntries.length)} worktrees have open terminals or uncommitted changes:`}
      </p>
      <ul className="m-0 list-disc space-y-1 pl-5 text-[13px]">
        {pendingEntries.map((entry) => (
          <li key={entry.path}>
            <strong>{entry.stream?.title ?? entry.branch ?? entry.path}</strong>
            {entry.blocker !== null && (
              <span className="text-[var(--text-muted)]"> — {entry.blocker}</span>
            )}
          </li>
        ))}
      </ul>
      <Notice tone="danger">
        <p>
          Continuing closes running terminals and discards uncommitted changes. Git branches stay.
        </p>
      </Notice>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}

interface WorktreeRowProps {
  entry: WorktreeEntry;
  dispatch: ReturnType<typeof useDispatch>;
  onSelectStream: (id: StreamId) => void;
  onForceCleanUp: (entry: WorktreeEntry) => void;
}

function WorktreeRow({ entry, dispatch, onSelectStream, onForceCleanUp }: WorktreeRowProps) {
  const { stream, repositoryId } = entry;
  const busy = dispatch.isPending;
  // Clean up a finished stream's worktree, or a stray one; a missing folder is pruned from git.
  const cleanUp: (() => void) | null =
    entry.kind === "finished" && stream
      ? () => {
          if (entry.forceCleanable) {
            onForceCleanUp(entry);
          } else {
            dispatch.mutate({ type: "retire_environment", streamId: stream.id, force: false });
          }
        }
      : entry.kind === "orphaned" && repositoryId !== null
        ? () => {
            if (entry.forceCleanable) {
              onForceCleanUp(entry);
            } else {
              dispatch.mutate({
                type: "remove_worktree",
                repositoryId,
                path: entry.path,
                force: false,
              });
            }
          }
        : entry.kind === "missing" && repositoryId !== null
          ? () => {
              if (stream) {
                dispatch.mutate({
                  type: "retire_environment",
                  streamId: stream.id,
                  force: false,
                });
              } else {
                dispatch.mutate({ type: "prune_worktrees", repositoryId });
              }
            }
          : null;
  const changes =
    entry.changedPaths !== null && entry.changedPaths > 0
      ? `${String(entry.changedPaths)} uncommitted ${entry.changedPaths === 1 ? "change" : "changes"}`
      : null;
  return (
    <>
      <div className="worktree-main">
        <div className="row">
          {stream ? (
            <Button
              type="button"
              variant="link"
              onClick={() => {
                onSelectStream(stream.id);
              }}
            >
              {stream.title}
            </Button>
          ) : (
            <strong>{entry.branch ?? "No branch"}</strong>
          )}
          {entry.repository !== null && (
            <span className="text-[var(--text-muted)]">{entry.repository}</span>
          )}
          {stream && entry.branch !== null && (
            <span className="inline-flex items-center gap-1 text-[var(--text-muted)] mono">
              <BranchIcon className="size-3.5 shrink-0" />
              <span>{entry.branch}</span>
            </span>
          )}
        </div>
        <span className="mono text-[var(--text-muted)] truncate" title={entry.path}>
          {entry.path}
        </span>
        {entry.blocker !== null ? (
          <span className="text-[var(--danger)]">
            {entry.forceCleanable ? "Needs confirmation" : "Can't clean up yet"}: {entry.blocker}.
          </span>
        ) : (
          changes !== null && <span className="text-[var(--text-muted)]">{changes}</span>
        )}
      </div>
      <div className="row">
        {entry.kind !== "missing" && (
          <Button
            variant="outline"
            size="standard"
            iconLeft={<FolderIcon />}
            onClick={() => void backend.revealPath(entry.path)}
          >
            Show in Finder
          </Button>
        )}
        {cleanUp !== null && (
          <Button
            loading={
              busy &&
              ((dispatch.variables.type === "retire_environment" &&
                dispatch.variables.streamId === stream?.id) ||
                (dispatch.variables.type === "remove_worktree" &&
                  dispatch.variables.path === entry.path) ||
                (dispatch.variables.type === "prune_worktrees" &&
                  dispatch.variables.repositoryId === repositoryId))
            }
            variant="outline"
            size="standard"
            disabled={
              busy || (entry.kind !== "missing" && entry.blocker !== null && !entry.forceCleanable)
            }
            onClick={cleanUp}
          >
            Clean up
          </Button>
        )}
      </div>
    </>
  );
}
