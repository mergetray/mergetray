import type { CommentStatus } from "../bindings/CommentStatus";

const plural = (n: number, word: string) => `${String(n)} ${word}${n === 1 ? "" : "s"}`;

/** The file header chip: open and resolved counts. Won't fix counts as resolved. */
export function commentChipLabel(comments: readonly { status: CommentStatus }[]): string {
  const open = comments.filter((c) => c.status === "open").length;
  const resolved = comments.length - open;
  if (resolved === 0) return plural(open, "open comment");
  if (open === 0) return plural(resolved, "resolved comment");
  return `${String(resolved)} resolved · ${plural(open, "open comment")}`;
}
