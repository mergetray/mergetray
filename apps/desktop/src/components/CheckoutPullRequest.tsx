import { apiErrorOf } from "../api";
import { useDispatch, useStreamDetail } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { ApiError } from "../bindings/ApiError";
import type { StreamId } from "../bindings/StreamId";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { FolderInUse } from "./FolderInUse";

/** An open pull request whose stream has no worktree yet: what to check out. */
export function uncheckedPullRequest(detail: StreamDetail) {
  const pull = detail.pullRequest?.snapshot;
  return detail.environment === null && pull?.state === "open" ? pull : null;
}

/**
 * Checks a pull request's branch out for its stream: where git already has
 * it, or in a new worktree. Nothing shows once the stream has a worktree.
 * When another stream is using the folder the branch is in, it says which,
 * and offers to move the folder over in one click.
 */
export function CheckoutPullRequest({
  detail,
  primary = false,
}: {
  detail: StreamDetail;
  primary?: boolean;
}) {
  const checkout = useDispatch();
  const pull = uncheckedPullRequest(detail);
  if (pull === null) return null;
  const streamId = detail.summary.stream.id;
  const checkOut = () => {
    checkout.mutate({ type: "ensure_environment", streamId });
  };
  const error = checkout.isError ? apiErrorOf(checkout.error) : null;
  const holder =
    error?.kind === "conflict" && error.existingStreamId !== streamId
      ? error.existingStreamId
      : null;
  return (
    <>
      {holder === null && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            checkOut();
          }}
        >
          <Button
            type="submit"
            variant={primary ? "solid" : "outline"}
            {...(primary ? { className: "button-primary" } : {})}
            title={`Check out ${pull.headBranch} for this stream`}
            disabled={checkout.isPending}
          >
            {checkout.isPending ? "Checking out…" : `Check out #${String(pull.number)}`}
          </Button>
        </form>
      )}
      {error !== null &&
        (holder === null ? (
          <ErrorNotice error={error} />
        ) : (
          <HeldElsewhere
            holder={holder}
            branch={pull.headBranch}
            error={error}
            onFreed={() => {
              checkout.reset();
              checkOut();
            }}
          />
        ))}
    </>
  );
}

/**
 * The branch is in a folder another stream is using. If that stream can let
 * go of it without anything being removed (a worktree made outside MergeTray,
 * or the local checkout), one click moves the folder to this stream.
 */
function HeldElsewhere({
  holder,
  branch,
  error,
  onFreed,
}: {
  holder: StreamId;
  branch: string;
  error: ApiError;
  onFreed: () => void;
}) {
  const other = useStreamDetail(holder);
  const release = useDispatch();
  if (other.data === undefined)
    return <ErrorNotice error={other.isError ? apiErrorOf(other.error) : error} />;
  const title = other.data.summary.stream.title;
  const environment = other.data.environment?.environment;
  if (environment === undefined) return <ErrorNotice error={error} />;
  // Retiring MergeTray's own worktree deletes it, so that isn't one click.
  const releasable =
    environment.state === "active" &&
    (environment.kind === "existing_worktree" || environment.kind === "local_checkout");
  return (
    <FolderInUse
      folder={environment.path}
      branch={branch}
      holder={title}
      action={
        releasable ? (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              release.mutate(
                { type: "release_environment", streamId: holder, environmentId: environment.id },
                { onSuccess: onFreed },
              );
            }}
          >
            <Button type="submit" variant="solid" disabled={release.isPending}>
              {release.isPending ? "Moving…" : "Move folder to this stream"}
            </Button>
            <p>The folder and its changes stay in place.</p>
          </form>
        ) : (
          <p>This folder cannot be released here. Manage its worktree in “{title}”.</p>
        )
      }
      error={release.isError ? <ErrorNotice error={apiErrorOf(release.error)} /> : undefined}
    />
  );
}
