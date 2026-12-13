import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { ErrorNotice } from "./ErrorNotice";
import { Notice } from "./Notice";

/**
 * Where work needs the stream's worktree and it's retired or missing: say so
 * and recreate it right there. Nothing when the worktree is usable.
 */
export function RecreateWorktreeNotice({ detail }: { detail: StreamDetail }) {
  const dispatch = useDispatch();
  const view = detail.environment;
  if (!view) return null;
  const { environment, health } = view;
  if (health.state !== "retired" && health.state !== "missing") return null;

  if (environment.kind === "standalone") {
    return (
      <Notice tone="danger">
        <p>Restore the working folder at {environment.path} before continuing.</p>
      </Notice>
    );
  }
  const local = environment.kind === "local_checkout";
  // A worktree made outside MergeTray is only set aside when retired, never removed.
  const existing = environment.kind === "existing_worktree" && health.state === "retired";
  const message = local
    ? "This stream stopped using the local checkout."
    : existing
      ? `This stream stopped using the worktree at ${environment.path}.`
      : health.state === "retired"
        ? "This stream's worktree was removed and its branch kept."
        : "This stream's worktree folder is gone.";
  const label = local
    ? "Use local checkout again"
    : existing
      ? "Use worktree again"
      : "Recreate worktree";

  return (
    <>
      <Notice
        tone={health.state === "missing" ? "danger" : "warning"}
        action={{
          label: dispatch.isPending ? "Recreating…" : label,
          size: "compact",
          disabled: dispatch.isPending,
          onClick: () => {
            dispatch.mutate({ type: "recreate_environment", streamId: detail.summary.stream.id });
          },
        }}
      >
        <p>{message}</p>
      </Notice>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}
