import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { Repository } from "../bindings/Repository";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamDetail } from "../bindings/StreamDetail";

export function repositoryName(repository: Repository | undefined): string {
  return repository?.repo?.name ?? repository?.clonePath.split("/").pop() ?? "No repository";
}

export function repositoryLabel(repository: Repository): string {
  return repository.repo
    ? `${repository.repo.owner}/${repository.repo.name}`
    : repositoryName(repository);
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
