import { githubMarkdown } from "../lib/githubMarkdown";
import { useColorScheme } from "../lib/colorScheme";
import { CommentImages, Prose } from "./Prose";

/** A comment or description written on GitHub. Its images load through the
 * core, in the app's color scheme where the comment offers both. Pass
 * `images={false}` for text that wasn't written on GitHub (an agent's or the
 * user's own), so its image addresses aren't fetched. */
export function GitHubProse({ body, images = true }: { body: string; images?: boolean }) {
  const scheme = useColorScheme();
  return (
    <CommentImages.Provider value={images}>
      <Prose text={githubMarkdown(body, scheme)} />
    </CommentImages.Provider>
  );
}
