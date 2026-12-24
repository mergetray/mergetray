import type { CodeComment } from "../bindings/CodeComment";
import type { StreamCode } from "../bindings/StreamCode";

export function allComments(code: StreamCode): CodeComment[] {
  return [...code.files.flatMap((file) => file.comments), ...code.unlistedComments];
}

const needsReason = (comment: CodeComment) =>
  comment.github?.pendingStatus === "needs_wont_fix_note";

/** Threads with replies or a new status GitHub doesn't have yet, won't fix first. */
export function waitingToPost(comments: readonly CodeComment[]): CodeComment[] {
  const waiting = comments.filter((c) => c.github?.pendingSync === true && !needsReason(c));
  return [
    ...waiting.filter((c) => c.status === "wont_fix"),
    ...waiting.filter((c) => c.status !== "wont_fix"),
  ];
}

/** Won't-fix threads that can't be posted until someone writes why. */
export function missingReasons(comments: readonly CodeComment[]): number {
  return comments.filter(needsReason).length;
}

const count = (n: number, one: string, many: string) => `${String(n)} ${n === 1 ? one : many}`;

/** What posting these does, such as "Post 3 replies to GitHub". */
export function postLabel(comments: readonly CodeComment[]): string {
  const replies = comments.reduce(
    (total, comment) => total + comment.replies.filter((reply) => reply.pendingSync).length,
    0,
  );
  if (replies > 0) return `Post ${count(replies, "reply", "replies")} to GitHub`;
  const threads = count(comments.length, "thread", "threads");
  const reopening = comments.filter((c) => c.github?.pendingStatus === "reopen").length;
  if (reopening === 0) return `Resolve ${threads} on GitHub`;
  return `${reopening === comments.length ? "Reopen" : "Update"} ${threads} on GitHub`;
}
