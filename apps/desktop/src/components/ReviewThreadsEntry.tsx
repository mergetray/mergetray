import { backend } from "../api";
import type { ReviewThread } from "../bindings/ReviewThread";
import { absoluteDate, relativeTime } from "../lib/format";
import { Badge } from "./Badge";
import { Expandable } from "./Expandable";
import { Button } from "./Button";

/** Review threads stacked to fit the stream sidebar. */
export function ReviewThreadsEntry({
  number,
  threads,
  at,
}: {
  number: number;
  threads: ReviewThread[];
  /** When the newest thread was started. */
  at: number;
}) {
  const open = threads.filter((thread) => !thread.resolved).length;
  return (
    <li className="action-item">
      <div className="action-summary">
        <span className="actor actor-github">github</span>
        <span className="action-label">Review comments on #{number}</span>
        <Badge tone={open > 0 ? "warning" : "success"}>
          {open > 0 ? `${String(open)} open` : "All resolved"}
        </Badge>
        <span className="text-[var(--text-muted)] action-time" title={absoluteDate(at)}>
          {relativeTime(at)}
        </span>
      </div>
      <ol className="review-threads">
        {threads.map((thread, index) => (
          <li key={thread.url ?? index} className="review-thread">
            <div className="review-thread-header">
              <strong>{thread.author === null ? "Unknown author" : `@${thread.author}`}</strong>
              <Badge tone={thread.resolved || thread.outdated ? "muted" : "warning"}>
                {thread.resolved ? "Resolved" : thread.outdated ? "Outdated" : "Open"}
              </Badge>
            </div>
            {thread.path !== null && (
              <p className="review-where">
                {thread.path}
                {thread.line === null ? "" : `:${String(thread.line)}`}
              </p>
            )}
            <Expandable className="review-body">
              {thread.body.replace(/\n\n<!-- mergetray-review-comment:[0-9a-f-]{36} -->$/, "")}
            </Expandable>
            <div className="review-thread-footer">
              {thread.comments > 1 && (
                <span className="text-[var(--text-muted)]">
                  {thread.comments - 1} {thread.comments === 2 ? "reply" : "replies"}
                </span>
              )}
              {thread.url !== null && (
                <Button
                  variant="link"
                  onClick={() => {
                    if (thread.url !== null) void backend.openUrl(thread.url);
                  }}
                >
                  Open thread on GitHub
                </Button>
              )}
            </div>
          </li>
        ))}
      </ol>
    </li>
  );
}
