/** Titles a stream gets before anyone names it; a pull request needs a real one. */
const UNNAMED = new Set(["", "Untitled stream"]);

/** The text under a `## heading` of the context doc, or "" without one. */
function section(doc: string, heading: string): string {
  const lines = doc.split("\n");
  const start = lines.findIndex((line) => line.trim().toLowerCase() === `## ${heading}`);
  if (start === -1) return "";
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((line) => /^#{1,2} /.test(line));
  return (end === -1 ? rest : rest.slice(0, end)).join("\n").trim();
}

/**
 * The template a pull request starts from, before an agent drafts a better
 * one: a summary from the context doc's Approach (or the whole doc), one line
 * per changed file (or per commit), its Testing notes, and the issue it closes.
 */
export function draftPullRequest({
  streamTitle,
  intent,
  commits,
  files,
  issue,
}: {
  streamTitle: string;
  intent: string;
  /** Newest first, as the core lists them. */
  commits: readonly { title: string }[];
  files: readonly { path: string; additions: number; deletions: number }[];
  /** Like "#694", or null without a linked issue. */
  issue: string | null;
}): { title: string; body: string } {
  const oldestFirst = [...commits].reverse();
  const title = UNNAMED.has(streamTitle.trim())
    ? (oldestFirst.at(-1)?.title ?? "Changes")
    : streamTitle.trim();
  const summary = section(intent, "approach") || (/^#{1,2} /m.test(intent) ? "" : intent.trim());
  const changes =
    files.length > 0
      ? files.map(
          (file) => `- \`${file.path}\` (+${String(file.additions)} −${String(file.deletions)})`,
        )
      : oldestFirst.map((commit) => `- ${commit.title}`);
  const testing = section(intent, "testing");
  const body = [
    summary === "" ? "" : `## Summary\n${summary}`,
    changes.length === 0 ? "" : `## Changes\n${changes.join("\n")}`,
    testing === "" ? "" : `## Testing\n${testing}`,
    issue === null ? "" : `Closes ${issue}`,
  ]
    .filter((part) => part !== "")
    .join("\n\n");
  return { title, body };
}
