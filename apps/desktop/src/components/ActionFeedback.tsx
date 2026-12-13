import { useSyncExternalStore } from "react";
import { actionFeedback } from "../api/actionFeedback";
import type { StreamSummary } from "../bindings/StreamSummary";
import { Button } from "./Button";
import { CheckIcon, CloseIcon } from "./Icons";
import { IconButton } from "./IconButton";
import { Notice } from "./Notice";
import { Spinner } from "./Spinner";

/** Progress stays visible when an action closes its menu or the person navigates away. */
export function ActionFeedback({ streams }: { streams: readonly StreamSummary[] }) {
  const entries = useSyncExternalStore(actionFeedback.subscribe, actionFeedback.snapshot);
  return (
    <div
      className="pointer-events-none fixed right-4 bottom-14 z-[60] flex max-h-[40vh] w-80 max-w-[calc(100vw-32px)] flex-col gap-2 overflow-y-auto"
      aria-label="Action progress"
    >
      {entries.map((entry) => {
        const stream = streams.find((summary) => summary.stream.id === entry.streamId);
        return entry.error !== null ? (
          <Notice
            key={entry.id}
            tone="danger"
            detail={entry.error.detail ?? undefined}
            className="pointer-events-auto shadow-[var(--shadow)]"
            onDismiss={() => {
              actionFeedback.dismiss(entry.id);
            }}
          >
            <strong>{entry.label} failed</strong>
            {stream && <span>{stream.stream.title}</span>}
            <p>{entry.error.message}</p>
          </Notice>
        ) : (
          <div
            key={entry.id}
            role="status"
            className="pointer-events-auto flex items-center gap-2 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] px-3 py-2 text-[13px] text-[var(--text)] shadow-[var(--shadow)]"
          >
            {entry.state === "pending" ? (
              <Spinner size="micro" label="Working" />
            ) : (
              <span className="text-[var(--done)] [&_svg]:size-4" aria-hidden="true">
                <CheckIcon />
              </span>
            )}
            <div className="min-w-0 flex-1">
              <p>{entry.state === "pending" ? `${entry.label}…` : entry.completed}</p>
              {stream && (
                <p className="truncate text-[11px] text-[var(--text-muted)]">
                  {stream.stream.title}
                </p>
              )}
            </div>
            {entry.state === "success" && entry.action !== undefined && (
              <Button
                variant="outline"
                size="compact"
                onClick={() => {
                  const action = entry.action;
                  actionFeedback.dismiss(entry.id);
                  void action?.onAction();
                }}
              >
                {entry.action.label}
              </Button>
            )}
            {entry.state === "success" && (
              <IconButton
                label="Dismiss progress"
                size="compact"
                onClick={() => {
                  actionFeedback.dismiss(entry.id);
                }}
              >
                <CloseIcon />
              </IconButton>
            )}
          </div>
        );
      })}
    </div>
  );
}
