import { apiErrorOf } from "../api";
import { useDispatch, useRepositories } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { canChangeRepository, repositoryLabel } from "../lib/repository";
import { ErrorNotice } from "./ErrorNotice";
import { FolderIcon } from "./Icons";
import { Select } from "./Select";

const NO_REPOSITORY = "";

/**
 * The repository, right above the first session's prompt, so the work starts
 * in the right one. Choosing another also brings that repository's default
 * workflow. Gone once the stream has a session, worktree, or pull request.
 */
export function FirstSessionRepository({
  detail,
  keepMounted = false,
}: {
  detail: StreamDetail;
  keepMounted?: boolean;
}) {
  const dispatch = useDispatch();
  const repositories = useRepositories();
  if (!canChangeRepository(detail) && !keepMounted) return null;
  const { stream } = detail.summary;
  const options = [
    { value: NO_REPOSITORY, label: "No repository" },
    ...(repositories.data ?? []).map(({ repository }) => ({
      value: repository.id,
      label: repositoryLabel(repository),
    })),
  ];
  return (
    <div className="session-start-repository">
      <FolderIcon />
      <Select
        label="Repository"
        value={stream.repositoryId ?? NO_REPOSITORY}
        valueLabel={
          detail.repository === null
            ? "No repository"
            : repositoryLabel(detail.repository.repository)
        }
        options={options}
        disabled={keepMounted || dispatch.isPending}
        onChange={(next) => {
          dispatch.mutate({
            type: "move_stream",
            streamId: stream.id,
            repositoryId: next === NO_REPOSITORY ? null : next,
          });
        }}
      />
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}
