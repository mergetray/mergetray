import { backend } from "../api";
import { LinkIcon } from "./Icons";

/** Opens the pull request a next step is about. It says GitHub, so it can't
 *  be taken for doing the step. */
export function OpenOnGitHub({ number, url }: { number: number; url: string }) {
  const label = `Open #${String(number)} on GitHub`;
  return (
    <button
      type="button"
      className="next-move-link"
      title={label}
      aria-label={label}
      onClick={() => void backend.openUrl(url)}
    >
      GitHub
      <LinkIcon />
    </button>
  );
}
