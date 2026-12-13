/**
 * A commit message drafted from what's being committed, as in the stream
 * prototype. You can edit it before committing.
 */

interface Draft {
  streamTitle: string;
  files: readonly { path: string; isNew: boolean }[];
  /** The linked issue's reference, such as "#694". */
  issue: string | null;
  /** Whether the branch has no commits of its own yet. */
  firstCommit: boolean;
}

const shortPath = (path: string) => path.split("/").at(-1) ?? path;

export function draftCommit({ streamTitle, files, issue, firstCommit }: Draft): {
  title: string;
  body: string;
} {
  if (firstCommit) {
    const named = streamTitle.trim() !== "" && streamTitle !== "Untitled stream";
    const list = files.map((file) => `- ${file.isNew ? "Add" : "Update"} ${file.path}`).join("\n");
    return {
      title: named ? streamTitle.trim() : "Initial changes",
      body: issue === null ? list : `${list}\n\nRefs ${issue}`,
    };
  }
  const verb = files.every((file) => file.isNew) ? "Add" : "Update";
  const names = files
    .slice(0, 3)
    .map((file) => shortPath(file.path))
    .join(", ");
  return { title: `${verb} ${names}${files.length > 3 ? " and more" : ""}`, body: "" };
}
