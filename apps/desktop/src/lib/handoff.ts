import type { LinearHandoff } from "../bindings/LinearHandoff";
import type { Repository } from "../bindings/Repository";

/** The closest registered clone containing Linear's working directory. */
export function matchHandoffRepository(
  workDir: string | null,
  repositories: readonly Repository[],
) {
  if (!workDir) return undefined;
  return repositories
    .map((repository) => ({ repository, clone: repository.clonePath.replace(/\/+$/, "") }))
    .filter(({ clone }) => workDir === clone || workDir.startsWith(`${clone}/`))
    .sort((a, b) => b.clone.length - a.clone.length)
    .at(0)?.repository;
}

/** The draft intent for a Linear handoff: a labeled line, linked to the issue when possible, then Linear's prompt. */
export function handoffIntent(handoff: LinearHandoff): string {
  const issue =
    handoff.url === null ? handoff.identifier : `[${handoff.identifier}](${handoff.url})`;
  return `Linear handoff snapshot for ${issue}\n\n${handoff.prompt}`;
}
