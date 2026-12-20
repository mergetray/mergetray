import type { Stream } from "../bindings/Stream";

/**
 * Whether the stream being viewed was just archived by something other than
 * the person (a workflow, an agent, pull request sync). Archiving it yourself
 * already leaves it.
 *
 * The core always records a closure when it archives, so a done stream with no
 * closure is the optimistic render of the person's own archive, not someone
 * else's. Once the server's copy arrives, `before` is already done.
 */
export function archivedElsewhere(before: Stream | null, after: Stream | null): boolean {
  if (before === null || after === null) return false;
  if (before.id !== after.id || before.attention === "done") return false;
  if (after.attention !== "done" || after.closure === null) return false;
  return after.closure.closedBy !== "human";
}
