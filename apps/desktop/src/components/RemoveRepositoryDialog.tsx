import { useState } from "react";
import { apiErrorOf } from "../api";
import { useAttachedWorkflows, useDispatch, useStreams, useWorkflows } from "../api/queries";
import type { Repository } from "../bindings/Repository";
import { repositoryLabel } from "../lib/repository";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { Spinner } from "./Spinner";

const MAX_LISTED = 5;

function plural(count: number, singular: string, pluralWord = `${singular}s`): string {
  return `${String(count)} ${count === 1 ? singular : pluralWord}`;
}

function ItemList({ items }: { items: readonly string[] }) {
  const shown = items.slice(0, MAX_LISTED);
  const remaining = items.length - shown.length;
  return (
    <ul className="m-0 mt-1 list-disc space-y-0.5 pl-4">
      {shown.map((item, index) => (
        <li key={`${String(index)}-${item}`}>{item}</li>
      ))}
      {remaining > 0 && <li>and {String(remaining)} more</li>}
    </ul>
  );
}

/** Confirms removing a repository after checking for open streams and routines. */
export function RemoveRepositoryDialog({
  repository,
  onClose,
  onRemoved,
}: {
  repository: Repository;
  onClose: () => void;
  onRemoved: () => void;
}) {
  const streams = useStreams();
  const workflows = useWorkflows();
  const attachedWorkflows = useAttachedWorkflows();
  const dispatch = useDispatch();
  const [removeArchivedStreams, setRemoveArchivedStreams] = useState(false);

  const loading = streams.isPending || workflows.isPending || attachedWorkflows.isPending;
  const loadError = streams.error ?? workflows.error ?? attachedWorkflows.error;

  const repoStreams = (streams.data ?? []).filter(
    (summary) => summary.stream.repositoryId === repository.id,
  );
  const openStreams = repoStreams.filter((summary) => summary.stream.attention !== "done");
  const archivedStreams = repoStreams.filter((summary) => summary.stream.attention === "done");

  const blockingRoutines = (workflows.data ?? []).filter(
    ({ workflow }) =>
      workflow.state !== "archived" && workflow.definition.repositoryIds.includes(repository.id),
  );
  const blockingWorkflows = (attachedWorkflows.data ?? []).filter(({ definition }) =>
    definition.repositoryIds.includes(repository.id),
  );

  const blocked =
    openStreams.length > 0 || blockingRoutines.length > 0 || blockingWorkflows.length > 0;
  const canRemove = !loading && loadError === null && !blocked && !dispatch.isPending;

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title={`Remove ${repositoryLabel(repository)}?`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={!canRemove}
            onClick={() => {
              dispatch.mutate(
                {
                  type: "remove_repository",
                  repositoryId: repository.id,
                  removeArchivedStreams: archivedStreams.length > 0 && removeArchivedStreams,
                },
                { onSuccess: onRemoved },
              );
            }}
          >
            Remove repository
          </Button>
        </>
      }
    >
      <p className="text-[var(--text-muted)]">
        Stops tracking this repository in MergeTray. Your local clone at{" "}
        <span className="mono">{repository.clonePath}</span> stays on disk.
      </p>

      {loading ? (
        <Spinner label="Checking streams and routines" />
      ) : loadError !== null ? (
        <ErrorNotice error={apiErrorOf(loadError)} />
      ) : (
        <>
          {openStreams.length > 0 && (
            <Notice tone="danger">
              <p>
                {plural(openStreams.length, "open stream")}{" "}
                {openStreams.length === 1 ? "belongs" : "belong"} to this repository. Archive or
                move {openStreams.length === 1 ? "it" : "them"} first.
              </p>
              <ItemList items={openStreams.map((summary) => summary.stream.title)} />
            </Notice>
          )}

          {blockingRoutines.length > 0 && (
            <Notice tone="danger">
              <p>
                {plural(blockingRoutines.length, "routine")}{" "}
                {blockingRoutines.length === 1 ? "uses" : "use"} this repository. Archive or edit{" "}
                {blockingRoutines.length === 1 ? "it" : "them"} first.
              </p>
              <ItemList items={blockingRoutines.map(({ workflow }) => workflow.definition.name)} />
            </Notice>
          )}

          {blockingWorkflows.length > 0 && (
            <Notice tone="danger">
              <p>
                {plural(blockingWorkflows.length, "workflow")}{" "}
                {blockingWorkflows.length === 1 ? "is" : "are"} scoped to this repository. Archive
                or edit {blockingWorkflows.length === 1 ? "it" : "them"} first.
              </p>
              <ItemList items={blockingWorkflows.map(({ definition }) => definition.name)} />
            </Notice>
          )}

          {archivedStreams.length > 0 && (
            <Checkbox
              checked={removeArchivedStreams}
              onChange={setRemoveArchivedStreams}
              disabled={blocked || dispatch.isPending}
              label="Also remove all archived streams"
              description={
                removeArchivedStreams
                  ? `Permanently deletes ${plural(archivedStreams.length, "archived stream")} and ${archivedStreams.length === 1 ? "its" : "their"} history from MergeTray.`
                  : `${plural(archivedStreams.length, "archived stream")} will stay in MergeTray without a repository unless checked.`
              }
            />
          )}
        </>
      )}

      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
