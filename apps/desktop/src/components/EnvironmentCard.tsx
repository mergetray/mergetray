import { StreamSection } from "./StreamSection";
import { DescriptionList } from "./DescriptionList";
import { Badge, type BadgeTone } from "./Badge";
import { Fragment, useState, type ReactNode } from "react";
import { useMutation } from "@tanstack/react-query";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useEnvironmentInspection, useStreamDeviceContext } from "../api/queries";
import type { Environment } from "../bindings/Environment";
import type { EnvironmentHealth } from "../bindings/EnvironmentHealth";
import type { EnvironmentInspection } from "../bindings/EnvironmentInspection";
import type { StreamDetail } from "../bindings/StreamDetail";
import { absoluteDate, relativeTime } from "../lib/format";
import { HealthBadge } from "./Badges";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { Modal } from "./Modal";
import { ErrorNotice } from "./ErrorNotice";
import { ArrowDownIcon, BranchIcon, FolderIcon, TerminalIcon } from "./Icons";
import { IconButton } from "./IconButton";
import { Notice } from "./Notice";
import { StatusDot } from "./StatusDot";
import { DetailCard, DetailCardActions, DetailCardBody, DetailCardHeader } from "./DetailCard";

interface EnvironmentCardProps {
  detail: StreamDetail;
  onOpenTerminal: () => void;
}

export const HEALTH_BADGE: Record<EnvironmentHealth["state"], { label: string; tone: BadgeTone }> =
  {
    ready: { label: "Ready", tone: "success" },
    retired: { label: "Retired", tone: "muted" },
    missing: { label: "Missing", tone: "danger" },
    clone_missing: { label: "Repository folder missing", tone: "danger" },
    unrecognized: { label: "Unrecognized", tone: "danger" },
  };

const shortSha = (sha: string) => sha.slice(0, 7);
const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** Where this stream's files, shells, and processes belong. */
export function EnvironmentCard({ detail, onOpenTerminal }: EnvironmentCardProps) {
  const dispatch = useDispatch();
  const [retiring, setRetiring] = useState(false);
  const { stream } = detail.summary;
  const repository = detail.repository;
  const view = detail.environment;
  const inspection = useEnvironmentInspection(stream.id, view !== null);

  if (!repository) {
    const health = inspection.data?.health ?? view?.health;
    const detachedWorktree = view !== null && view.environment.kind !== "standalone";
    return (
      <StreamSection title={detachedWorktree ? "Worktree" : "Working folder"} id="section-worktree">
        {view ? (
          <>
            <PathBlock path={view.environment.path} available={health?.state === "ready"} />
            {detachedWorktree ? (
              <p className="text-[var(--text-muted)]">
                This stream’s repository was removed from MergeTray.
              </p>
            ) : (
              health &&
              health.state !== "ready" && (
                <Notice tone="danger">
                  <p>Restore this working folder before continuing.</p>
                </Notice>
              )
            )}
            {inspection.isError && <ErrorNotice error={apiErrorOf(inspection.error)} />}
          </>
        ) : (
          <p className="detail-empty">A folder is created when you start a session or terminal.</p>
        )}
      </StreamSection>
    );
  }

  const error = dispatch.isError ? <ErrorNotice error={apiErrorOf(dispatch.error)} /> : null;

  if (!view) {
    // A pull request's stream checks out the pull request's own branch.
    const pr =
      stream.origin === "pull_request_sync" && detail.pullRequest?.snapshot.state === "open"
        ? detail.pullRequest.snapshot
        : undefined;
    return (
      <WorktreeSection>
        <DetailCard dashed>
          <DetailCardHeader
            icon={<FolderIcon />}
            kicker="Not created yet"
            badge={
              repository.health === "ok" ? undefined : <HealthBadge health={repository.health} />
            }
            meta={
              pr
                ? `Checks out #${String(pr.number)}'s branch, for example to review it with an agent.`
                : "Created when you first need it, for example when you open a terminal."
            }
          />
          <DetailCardBody>
            <DescriptionList layout="adaptive" density="compact">
              {pr && (
                <>
                  <dt>Branch</dt>
                  <dd>
                    <BranchIcon /> <span className="detail-ref">{pr.headBranch}</span>
                  </dd>
                </>
              )}
              <dt>Base</dt>
              <dd>
                <BranchIcon />{" "}
                <span className="detail-ref">
                  {repository.repository.repo !== null && "origin/"}
                  {pr ? pr.baseBranch : repository.repository.defaultBranch}
                </span>
              </dd>
            </DescriptionList>
          </DetailCardBody>
          <DetailCardBody>
            <DetailCardActions>
              <Button
                loading={dispatch.isPending && dispatch.variables.type === "ensure_environment"}
                variant="outline"
                size="standard"
                iconLeft={<FolderIcon />}
                disabled={dispatch.isPending || repository.health !== "ok"}
                onClick={() => {
                  dispatch.mutate({ type: "ensure_environment", streamId: stream.id });
                }}
              >
                {dispatch.isPending && dispatch.variables.type === "ensure_environment"
                  ? pr
                    ? "Checking out…"
                    : "Creating worktree…"
                  : pr
                    ? "Check out"
                    : "Create worktree"}
              </Button>
              <Button
                variant="outline"
                size="standard"
                iconLeft={<TerminalIcon />}
                disabled={repository.health !== "ok"}
                onClick={onOpenTerminal}
              >
                Open terminal
              </Button>
            </DetailCardActions>
            {error}
          </DetailCardBody>
        </DetailCard>
      </WorktreeSection>
    );
  }

  const { environment, health } = view;
  const details = inspection.data ?? undefined;
  const badge = HEALTH_BADGE[health.state];
  const recreate = () => {
    dispatch.mutate({ type: "recreate_environment", streamId: stream.id });
  };

  if (environment.kind !== "worktree") {
    return (
      <CheckoutCard
        detail={detail}
        environment={environment}
        health={health}
        inspection={details}
        onOpenTerminal={onOpenTerminal}
        onUseAgain={recreate}
        error={error}
        pending={dispatch.isPending}
      />
    );
  }

  const when =
    health.state === "retired" && environment.retiredAt !== null
      ? { label: "Retired", at: environment.retiredAt }
      : { label: "Created", at: environment.createdAt };

  return (
    <WorktreeSection>
      <DetailCard>
        <DetailCardHeader
          icon={<FolderIcon />}
          tone={badge.tone}
          kicker={
            <span title={absoluteDate(when.at)}>
              {when.label} {relativeTime(when.at)}
            </span>
          }
          badge={<Badge tone={badge.tone}>{badge.label}</Badge>}
          title={<span className="detail-card-title-mono">{environment.branch}</span>}
          meta={
            <span className="detail-branches">
              <BranchIcon />
              <span>from</span>
              <span className="detail-ref detail-ref-base">{environment.baseRef}</span>
              <span className="detail-sha" title={environment.baseCommit}>
                {shortSha(environment.baseCommit)}
              </span>
            </span>
          }
        />
        <DetailCardBody>
          <PathBlock path={environment.path} available={health.state === "ready"} />
          {details && <StatusFacts inspection={details} />}
          <HealthNotice
            health={health}
            unexpectedBranch={details?.unexpectedBranch ?? null}
            action={
              health.state === "retired" || health.state === "missing" ? (
                <Button
                  loading={dispatch.isPending}
                  variant="outline"
                  size="compact"
                  iconLeft={<FolderIcon />}
                  disabled={dispatch.isPending}
                  onClick={recreate}
                >
                  {dispatch.isPending ? "Recreating…" : "Recreate worktree"}
                </Button>
              ) : undefined
            }
          />
          {error}
        </DetailCardBody>
        {health.state === "ready" && (
          <DetailCardBody>
            <DetailCardActions>
              <Button
                variant="outline"
                size="standard"
                iconLeft={<TerminalIcon />}
                onClick={onOpenTerminal}
              >
                Terminal
              </Button>
              {repository.repository.repo && (
                <Button
                  loading={dispatch.isPending && dispatch.variables.type === "pull_latest"}
                  variant="outline"
                  size="standard"
                  iconLeft={<ArrowDownIcon />}
                  title="Pull the latest commits into this worktree's branch"
                  disabled={
                    dispatch.isPending ||
                    details?.changedPaths !== 0 ||
                    details.unexpectedBranch !== null
                  }
                  onClick={() => {
                    dispatch.mutate({ type: "pull_latest", streamId: stream.id });
                  }}
                >
                  {dispatch.isPending && dispatch.variables.type === "pull_latest"
                    ? "Pulling…"
                    : "Pull latest"}
                </Button>
              )}
              <Button
                variant="ghost"
                size="standard"
                className="detail-card-actions-end"
                onClick={() => {
                  setRetiring(true);
                }}
              >
                Clean up…
              </Button>
            </DetailCardActions>
          </DetailCardBody>
        )}
      </DetailCard>
      {retiring && (
        <RetireDialog
          detail={detail}
          inspection={details}
          onClose={() => {
            setRetiring(false);
          }}
        />
      )}
    </WorktreeSection>
  );
}

/**
 * A stream working in a folder MergeTray didn't make: the repository's own
 * checkout, or a worktree made elsewhere that already had the branch. Nothing
 * here removes the folder: stopping only frees it for another stream.
 */
function CheckoutCard({
  detail,
  environment,
  health,
  inspection,
  onOpenTerminal,
  onUseAgain,
  error,
  pending,
}: {
  detail: StreamDetail;
  environment: Environment;
  health: EnvironmentHealth;
  inspection: EnvironmentInspection | undefined;
  onOpenTerminal: () => void;
  onUseAgain: () => void;
  error: ReactNode;
  pending: boolean;
}) {
  const stop = useDispatch(undefined, { errorNotice: "global" });
  const { stream } = detail.summary;
  const local = environment.kind === "local_checkout";
  const running = detail.terminals.some((terminal) => terminal.running);
  const badge: { label: string; tone: BadgeTone } =
    health.state === "retired"
      ? { label: "Not in use", tone: "muted" }
      : HEALTH_BADGE[health.state];
  const canUseAgain = health.state === "retired" || (!local && health.state === "missing");

  return (
    <WorktreeSection>
      <DetailCard>
        <DetailCardHeader
          icon={<FolderIcon />}
          tone={badge.tone}
          kicker={local ? "Local checkout" : "Existing worktree"}
          badge={<Badge tone={badge.tone}>{badge.label}</Badge>}
          title={<span className="detail-card-title-mono">{environment.branch}</span>}
          meta={
            local
              ? "No worktree. This stream works in the repository’s own folder."
              : "Made outside MergeTray, with this branch already checked out."
          }
        />
        <DetailCardBody>
          <PathBlock path={environment.path} available={health.state === "ready"} />
          {inspection && <StatusFacts inspection={inspection} />}
          {(health.state !== "retired" || canUseAgain) && (
            <HealthNotice
              health={health}
              // A local checkout follows whatever branch is checked out.
              unexpectedBranch={local ? null : (inspection?.unexpectedBranch ?? null)}
              message={
                health.state === "retired"
                  ? `This stream stopped using the ${local ? "checkout" : "worktree"}.`
                  : undefined
              }
              action={
                canUseAgain ? (
                  <Button
                    loading={pending}
                    variant="outline"
                    size="compact"
                    iconLeft={<FolderIcon />}
                    disabled={pending}
                    onClick={onUseAgain}
                  >
                    {health.state === "missing"
                      ? "Recreate worktree"
                      : local
                        ? "Use local checkout again"
                        : "Use worktree again"}
                  </Button>
                ) : undefined
              }
            />
          )}
          {error}
          {stop.isError && <ErrorNotice error={apiErrorOf(stop.error)} />}
        </DetailCardBody>
        {health.state === "ready" && (
          <DetailCardBody>
            <DetailCardActions>
              <Button
                variant="outline"
                size="standard"
                iconLeft={<TerminalIcon />}
                onClick={onOpenTerminal}
              >
                Terminal
              </Button>
              <Button
                loading={stop.isPending && stop.variables.type === "retire_environment"}
                variant="ghost"
                size="standard"
                className="detail-card-actions-end"
                disabled={stop.isPending || running}
                title={
                  running
                    ? `Close its terminals to stop using the ${local ? "checkout" : "worktree"}.`
                    : "Frees the folder for another stream. Nothing is deleted."
                }
                onClick={() => {
                  stop.mutate({ type: "retire_environment", streamId: stream.id, force: false });
                }}
              >
                Stop using
              </Button>
            </DetailCardActions>
            {running && (
              <p className="detail-hint">
                Close its terminals to stop using the {local ? "checkout" : "worktree"}.
              </p>
            )}
          </DetailCardBody>
        )}
      </DetailCard>
    </WorktreeSection>
  );
}

/** The folder, shortened to ~ and broken only at slashes, with copy and reveal beside it. */
function PathBlock({ path, available }: { path: string; available: boolean }) {
  const isRemote = useStreamDeviceContext() !== undefined;
  const reveal = useMutation({ mutationFn: () => backend.revealPath(path) });
  const shown = path.replace(/^\/Users\/[^/]+(?=\/|$)/, "~");
  return (
    <>
      <div className="detail-path" data-available={available}>
        <span className="detail-path-text" title={path}>
          {shown.split("/").map((part, index, parts) => (
            <Fragment key={index}>
              {index > 0 && <wbr />}
              <span className="detail-path-segment">
                {part}
                {index < parts.length - 1 && "/"}
              </span>
            </Fragment>
          ))}
        </span>
        <CopyButton text={path} what="path" />
        {available && !isRemote && (
          <IconButton
            loading={reveal.isPending}
            size="compact"
            variant="ghost"
            label="Open in Finder"
            title="Open in Finder"
            disabled={reveal.isPending}
            onClick={() => {
              reveal.mutate();
            }}
          >
            <FolderIcon />
          </IconButton>
        )}
      </div>
      {reveal.isError && <ErrorNotice error={apiErrorOf(reveal.error)} />}
    </>
  );
}

/** The Worktree section, laid out like the stream's other sections. */
function WorktreeSection({ children }: { children: ReactNode }) {
  return (
    <StreamSection title="Worktree" id="section-worktree">
      {children}
    </StreamSection>
  );
}

/** What git says about the folder, as short colored facts that wrap. */
function StatusFacts({ inspection }: { inspection: EnvironmentInspection }) {
  const facts: { key: string; tone: BadgeTone; text: string; title?: string }[] = [];
  if (inspection.changedPaths !== null) {
    facts.push(
      inspection.changedPaths === 0
        ? { key: "changes", tone: "success", text: "Clean", title: "No uncommitted changes" }
        : {
            key: "changes",
            tone: "warning",
            text: plural(inspection.changedPaths, "changed file"),
            title: "Uncommitted changes, including untracked files",
          },
    );
  }
  if (inspection.commitsAheadOfBase !== null) {
    facts.push({
      key: "ahead",
      tone: inspection.commitsAheadOfBase > 0 ? "accent" : "muted",
      text: `${plural(inspection.commitsAheadOfBase, "commit")} on the branch`,
    });
  }
  if (inspection.unpushedCommits !== null && inspection.unpushedCommits > 0) {
    facts.push({
      key: "unpushed",
      tone: "warning",
      text: `${String(inspection.unpushedCommits)} not pushed`,
    });
  }
  if (inspection.runningTerminals > 0) {
    facts.push({
      key: "terminals",
      tone: "accent",
      text: plural(inspection.runningTerminals, "running terminal"),
    });
  }
  if (facts.length === 0) return null;
  return (
    <ul className="detail-facts" aria-label="Status">
      {facts.map((fact) => (
        <li key={fact.key} title={fact.title}>
          <StatusDot tone={fact.tone} />
          {fact.text}
        </li>
      ))}
    </ul>
  );
}

function HealthNotice({
  health,
  unexpectedBranch,
  message: override,
  action,
}: {
  health: EnvironmentHealth;
  unexpectedBranch: string | null;
  message?: string | undefined;
  action?: ReactNode;
}) {
  let message: string | null = null;
  switch (health.state) {
    case "missing":
      message = "The worktree folder is gone. Recreate it from its branch.";
      break;
    case "clone_missing":
      message =
        "The repository's folder is missing, so this worktree can't work until it's restored.";
      break;
    case "unrecognized":
      message = `${health.detail} MergeTray won't change this folder.`;
      break;
    case "retired":
      message =
        "The worktree was removed and its branch kept. Recreate it to continue from where you left off.";
      break;
    case "ready":
      if (unexpectedBranch !== null) {
        message = `${unexpectedBranch} is checked out instead of this stream's branch.`;
      }
      break;
  }
  message = override ?? message;
  if (message === null) return null;
  const danger = health.state !== "retired";
  return (
    <Notice tone={danger ? "danger" : "warning"} size="compact">
      <p>{message}</p>
      {action}
    </Notice>
  );
}

function RetireDialog({
  detail,
  inspection,
  onClose,
}: {
  detail: StreamDetail;
  inspection: EnvironmentInspection | undefined;
  onClose: () => void;
}) {
  const dispatch = useDispatch();
  const close = useDispatch(undefined, { errorNotice: "global" });
  const { stream } = detail.summary;
  const running = detail.terminals.filter((terminal) => terminal.running);
  const changed = inspection?.changedPaths ?? 0;
  const unpushed = inspection?.unpushedCommits ?? 0;
  const branch = detail.environment?.environment.branch ?? "";
  const blocked = changed > 0 || running.length > 0 || inspection === undefined;

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title="Clean up this worktree?"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending && dispatch.variables.type === "retire_environment"}
            variant="solid"
            size="large"
            disabled={blocked || dispatch.isPending}
            onClick={() => {
              dispatch.mutate(
                { type: "retire_environment", streamId: stream.id, force: false },
                { onSuccess: onClose },
              );
            }}
          >
            Clean up worktree
          </Button>
        </>
      }
    >
      <p className="text-[var(--text-muted)]">
        This deletes the folder but keeps the branch <span className="mono">{branch}</span>. You can
        recreate the worktree later.
      </p>
      {changed > 0 && (
        <Notice tone="danger">
          <p>
            {plural(changed, "uncommitted change")}. Commit or discard{" "}
            {changed === 1 ? "it" : "them"} first.
          </p>
        </Notice>
      )}
      {running.length > 0 && (
        <Notice
          tone="danger"
          action={{
            label: "Close terminal",
            size: "compact",
            disabled: close.isPending,
            onClick: () => {
              for (const terminal of running) {
                close.mutate({ type: "close_terminal", terminalId: terminal.session.id });
              }
            },
          }}
        >
          <p>A terminal is still running.</p>
        </Notice>
      )}
      {unpushed > 0 && (
        <p className="text-[var(--text-muted)]">
          {plural(unpushed, "commit")} {unpushed === 1 ? "isn't" : "aren't"} pushed.{" "}
          {unpushed === 1 ? "It stays" : "They stay"} on the branch.
        </p>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
