import { memo, useState } from "react";

import { useStreamCode } from "../api/queries";
import type { CodeComment } from "../bindings/CodeComment";
import type { CodeFile } from "../bindings/CodeFile";
import type { StreamId } from "../bindings/StreamId";
import { absoluteDate, relativeTime } from "../lib/format";
import { filesLabel, splitPath } from "../lib/transcript";
import { Button } from "./Button";
import { ChevronIcon } from "./Icons";
import { type CommentRound, commentRounds, CommentRow, OTHER_ROUND } from "./ReviewCard";

function Counts({ additions, deletions }: { additions: number; deletions: number }) {
  return (
    <span
      className="sess-files-counts"
      aria-label={`${String(additions)} added, ${String(deletions)} removed`}
    >
      {(additions > 0 || deletions === 0) && <span className="diff-add">+{additions}</span>}
      {deletions > 0 && <span className="diff-delete">−{deletions}</span>}
    </span>
  );
}

/**
 * The stream's changed files and review comments, docked above the session's
 * composer. They belong to the stream, so every session shows the same ones.
 */
export const SessionFiles = memo(function SessionFiles({
  streamId,
  onShowInCode,
  onShowComment,
}: {
  streamId: StreamId;
  /** Opens the Code tab, at `path` when given. */
  onShowInCode: (path?: string) => void;
  onShowComment: (id: string) => void;
}) {
  const code = useStreamCode(streamId, { type: "branch" });
  return (
    <SessionDock
      files={code.data?.files ?? []}
      rounds={code.data ? commentRounds(code.data) : []}
      onShowInCode={onShowInCode}
      onShowComment={onShowComment}
    />
  );
});

const plural = (count: number, word: string) => `${String(count)} ${word}${count === 1 ? "" : "s"}`;

/**
 * Where a group of comments stands, in the counts that apply: open (with
 * those being fixed apart), fixed, and won't fix.
 */
function Tally({ comments }: { comments: CodeComment[] }) {
  const fixing = comments.filter((c) => c.status === "open" && c.fixingBy !== null).length;
  const open = comments.filter((c) => c.status === "open").length - fixing;
  const fixed = comments.filter((c) => c.status === "resolved").length;
  const skipped = comments.filter((c) => c.status === "wont_fix").length;
  return (
    <span className="sess-tally">
      {open > 0 && <span className="sess-tally-open">{open} open</span>}
      {fixing > 0 && <span className="sess-tally-fixing">{fixing} fixing</span>}
      {fixed > 0 && <span className="sess-tally-fixed">✓ {fixed} fixed</span>}
      {skipped > 0 && <span>{skipped} won’t fix</span>}
    </span>
  );
}

/**
 * Two rows above the composer: the stream's review rounds, then its changed
 * files. Each opens upward into its list on its own; a row goes to it in Code.
 */
function SessionDock({
  files,
  rounds,
  onShowInCode,
  onShowComment,
}: {
  files: Pick<CodeFile, "path" | "additions" | "deletions">[];
  rounds: CommentRound[];
  onShowInCode: (path?: string) => void;
  onShowComment: (id: string) => void;
}) {
  const [filesRequested, setFilesOpen] = useState(false);
  const [commentsRequested, setCommentsOpen] = useState(false);
  // Rounds a person opened or closed; the rest are open while they have open comments.
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const comments = rounds.flatMap((round) => round.comments);
  const hasFiles = files.length > 0;
  const hasComments = comments.length > 0;
  // A row that emptied while open stays closed when it fills again.
  if (filesRequested && !hasFiles) setFilesOpen(false);
  if (commentsRequested && !hasComments) setCommentsOpen(false);
  if (!hasFiles && !hasComments) return null;
  const filesOpen = filesRequested && hasFiles;
  const commentsOpen = commentsRequested && hasComments;
  const reviews = rounds.filter((round) => round.key !== OTHER_ROUND).length;
  // Opening the row opens the newest review round, so it takes one click, not two.
  const latest = (rounds.find((round) => round.key !== OTHER_ROUND) ?? rounds[0])?.key;
  const additions = files.reduce((sum, file) => sum + file.additions, 0);
  const deletions = files.reduce((sum, file) => sum + file.deletions, 0);
  const reviewInCode = (
    <Button
      variant="ghost"
      size="compact"
      onClick={() => {
        onShowInCode();
      }}
    >
      Review in Code
    </Button>
  );
  return (
    <section className="sess-files" aria-label="Reviews and changed files">
      {hasComments && (
        <div
          className="sess-dock-part"
          data-list="comments"
          data-open={commentsOpen ? "true" : undefined}
        >
          <div className="sess-files-drawer" aria-hidden={!commentsOpen}>
            <div className="sess-files-clip">
              <ol className="sess-files-list sess-dock-comments">
                {rounds.map((round) => {
                  const isOpen = expanded[round.key] ?? round.open > 0;
                  return (
                    <li key={round.key} className="sess-round">
                      <button
                        type="button"
                        className="sess-round-h"
                        aria-expanded={isOpen}
                        tabIndex={commentsOpen ? undefined : -1}
                        onClick={() => {
                          setExpanded((value) => ({ ...value, [round.key]: !isOpen }));
                        }}
                      >
                        <ChevronIcon className="sess-round-chevron" />
                        <b>{round.title}</b>
                        <span className="sess-round-meta" title={absoluteDate(round.at)}>
                          {relativeTime(round.at)}
                        </span>
                        <span className="sess-round-meta">
                          {plural(round.comments.length, "comment")}
                        </span>
                        <Tally comments={round.comments} />
                      </button>
                      {isOpen && (
                        <ol className="rc-list sess-round-list">
                          {round.comments.map((comment) => (
                            <CommentRow
                              key={comment.id}
                              comment={comment}
                              onShowComment={onShowComment}
                              tabIndex={commentsOpen ? undefined : -1}
                            />
                          ))}
                        </ol>
                      )}
                    </li>
                  );
                })}
              </ol>
            </div>
          </div>
          <div className="sess-files-bar">
            <button
              type="button"
              className="sess-files-toggle"
              aria-expanded={commentsOpen}
              onClick={() => {
                if (!commentsOpen && latest !== undefined)
                  setExpanded((value) => (latest in value ? value : { ...value, [latest]: true }));
                setCommentsOpen(!commentsOpen);
              }}
            >
              {reviews > 0
                ? plural(reviews, "review")
                : (rounds[0]?.title ?? plural(comments.length, "comment"))}
              <ChevronIcon className="sess-files-chevron" />
            </button>
            {/* Open, each round's header carries its own counts. */}
            {!commentsOpen && <Tally comments={comments} />}
            <span className="sess-files-spacer" />
            {!hasFiles && reviewInCode}
          </div>
        </div>
      )}
      {hasFiles && (
        <div
          className="sess-dock-part"
          data-list="files"
          data-open={filesOpen ? "true" : undefined}
        >
          <div className="sess-files-drawer" aria-hidden={!filesOpen}>
            <div className="sess-files-clip">
              <ol className="sess-files-list">
                {files.map((file) => {
                  const { dir, name } = splitPath(file.path);
                  return (
                    <li key={file.path}>
                      <button
                        type="button"
                        className="sess-files-row"
                        title="Show in Code"
                        tabIndex={filesOpen ? undefined : -1}
                        onClick={() => {
                          onShowInCode(file.path);
                        }}
                      >
                        <span className="sess-files-path">
                          <span className="sess-files-dir">{dir}</span>
                          <span className="sess-files-name">{name}</span>
                        </span>
                        <Counts additions={file.additions} deletions={file.deletions} />
                      </button>
                    </li>
                  );
                })}
              </ol>
            </div>
          </div>
          <div className="sess-files-bar">
            <button
              type="button"
              className="sess-files-toggle"
              aria-expanded={filesOpen}
              onClick={() => {
                setFilesOpen(!filesOpen);
              }}
            >
              {filesLabel(files.length)}
              <ChevronIcon className="sess-files-chevron" />
            </button>
            <Counts additions={additions} deletions={deletions} />
            <span className="sess-files-spacer" />
            {reviewInCode}
          </div>
        </div>
      )}
    </section>
  );
}
