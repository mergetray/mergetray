import { useId, type ReactNode } from "react";

import { FolderInUseIcon } from "./Icons";

/** A home folder shortened to `~`, as people read paths. */
const homeRelative = (path: string) => path.replace(/^\/Users\/[^/]+(?=\/|$)/, "~");

/**
 * A folder this stream needs is another stream's: which folder, which
 * branch is in it, who has it, and the one thing to do about it.
 */
export function FolderInUse({
  folder,
  branch,
  holder,
  action,
  error,
}: {
  folder: string;
  branch: string;
  /** The stream working in the folder. */
  holder: string;
  /** What to do: a button, or why there's no one-click way. */
  action: ReactNode;
  error?: ReactNode;
}) {
  const titleId = useId();
  return (
    <section className="folder-in-use" role="alert" aria-labelledby={titleId}>
      <header className="folder-in-use-head">
        <span className="folder-in-use-icon">
          <FolderInUseIcon />
        </span>
        <div>
          <h3 id={titleId}>Folder in use</h3>
          <p>Only one stream can work in a folder at a time.</p>
        </div>
      </header>
      <dl className="folder-in-use-facts">
        <dt>Folder</dt>
        <dd className="mono" title={folder}>
          {homeRelative(folder)}
        </dd>
        <dt>Branch</dt>
        <dd className="mono">{branch}</dd>
        <dt>Used by</dt>
        <dd>{holder}</dd>
      </dl>
      <footer className="folder-in-use-action">
        {action}
        {error}
      </footer>
    </section>
  );
}
