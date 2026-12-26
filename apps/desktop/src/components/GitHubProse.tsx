import { createContext, useContext } from "react";

import { useDispatch } from "../api/queries";
import type { EditAccess } from "../bindings/EditAccess";
import type { PullRequest } from "../bindings/PullRequest";
import { githubMarkdown } from "../lib/githubMarkdown";
import { useColorScheme } from "../lib/colorScheme";
import { taskBoxes } from "../lib/markdownTasks";
import { CommentImages, Prose } from "./Prose";

/** The pull request whose description and comments are shown, so their task boxes can be ticked. */
export const TaskPullRequest = createContext<PullRequest | null>(null);

/** Where a body's task boxes are ticked: the description (`commentId` null) or a
 * comment of the surrounding `TaskPullRequest`, and whether GitHub lets you. */
export interface TaskTarget {
  commentId: string | null;
  /** Missing in snapshots recorded before it was fetched. */
  access: EditAccess | undefined;
}

/** A comment or description written on GitHub. Its images load through the
 * core, in the app's color scheme where the comment offers both. Pass
 * `images={false}` for text that wasn't written on GitHub (an agent's or the
 * user's own), so its image addresses aren't fetched. With `tasks`, its task
 * boxes tick on GitHub when GitHub lets you edit it, and say why not otherwise. */
export function GitHubProse({
  body,
  images = true,
  tasks,
}: {
  body: string;
  images?: boolean;
  tasks?: TaskTarget;
}) {
  const scheme = useColorScheme();
  const pr = useContext(TaskPullRequest);
  const refresh = useDispatch();
  // A refused tick may mean the text changed on GitHub: show its latest.
  const tick = useDispatch(() => {
    if (pr !== null) refresh.mutate({ type: "refresh_pull_request", pullRequestId: pr.id });
  });
  const text = githubMarkdown(body, scheme);
  let onTask: ((index: number, checked: boolean) => void) | null = null;
  let reason: string | null = null;
  if (tasks !== undefined && pr !== null) {
    if (tasks.access === undefined) reason = "Refresh the pull request to tick this here.";
    else if (!tasks.access.allowed)
      reason = tasks.access.reason ?? "GitHub doesn't let you edit it.";
    else if (tick.isPending || refresh.isPending) reason = "Saving to GitHub…";
    // Boxes are counted in GitHub's text; the cleaned text must have the same ones.
    else if (taskBoxes(text).length !== taskBoxes(body).length) reason = "Tick this one on GitHub.";
    else {
      // Shown only if the renderer reads the boxes differently.
      reason = "Tick this one on GitHub.";
      onTask = (index, checked) => {
        tick.mutate({
          type: "set_pull_request_task",
          streamId: pr.streamId,
          commentId: tasks.commentId,
          index,
          checked,
          fromBody: body,
        });
      };
    }
  }
  return (
    <CommentImages.Provider value={images}>
      <Prose text={text} onTask={onTask} readOnlyReason={reason} />
    </CommentImages.Provider>
  );
}
