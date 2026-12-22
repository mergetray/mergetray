import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { Repository } from "../bindings/Repository";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamDetail } from "../bindings/StreamDetail";

export function repositoryFolderName(path: string): string {
  const trimmed = path.replace(/\/+$/, "");
  const name = trimmed.split("/").pop();
  return name !== undefined && name !== "" ? name : path;
}

export function repositoryName(repository: Repository | undefined): string {
  if (repository === undefined) return "No repository";
  return repository.repo?.name ?? repositoryFolderName(repository.clonePath);
}

export function repositoryLabel(repository: Repository): string {
  return repository.repo
    ? `${repository.repo.owner}/${repository.repo.name}`
    : repositoryName(repository);
}

/** Canonical grouping key: GitHub owner/name (case-insensitive) when known, else the repository ID. */
export function repositoryWeaveKey(repository: Repository): string {
  if (repository.repo !== null) {
    return `github:${repository.repo.owner.toLowerCase()}/${repository.repo.name.toLowerCase()}`;
  }
  return `repo:${repository.id}`;
}

/** The names of these repositories. */
export function defaultRepositories(
  repositories: readonly RepositoryView[] | undefined,
  ids: readonly RepositoryId[],
): string[] {
  return (repositories ?? [])
    .filter(({ repository }) => ids.includes(repository.id))
    .map(({ repository }) => repositoryLabel(repository));
}

/** Whether launching `provider` in `view` should first ask to trust repository config. */
export function needsAgentConfigPrompt(
  view: RepositoryView | null | undefined,
  provider: SessionProvider,
): boolean {
  if (view === null || view === undefined) return false;
  const trusted = view.repository.agentConfigTrusted;
  if (provider === "antigravity") return trusted !== true;
  if (trusted !== null) return false;
  return !(provider === "codex" && view.codexConfigTrusted);
}

/**
 * Whether the stream can still change repository: nothing ties it to one yet
 * (no worktree, pull request, or session). The core refuses a worktree or a
 * pull request; sessions ran in the repository's code.
 */
export function canChangeRepository(detail: StreamDetail): boolean {
  return detail.environment === null && detail.pullRequest === null && detail.sessions.length === 0;
}

/** Where a repository move from the first-session picker stands. */
export interface RepositoryMove {
  pending: boolean;
  failed: boolean;
  /** The repository last asked for; `undefined` when none was. */
  requested: RepositoryId | null | undefined;
}

/**
 * Whether the first session must wait for a repository move: while it runs,
 * after it fails (until the person picks again), and until the stream's detail
 * shows the new repository. Starting sooner could prepare the old one.
 */
export function waitingOnRepositoryMove(
  move: RepositoryMove,
  current: RepositoryId | null,
): boolean {
  return (
    move.pending || move.failed || (move.requested !== undefined && move.requested !== current)
  );
}
