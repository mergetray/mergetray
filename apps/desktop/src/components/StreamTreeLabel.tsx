import type { MouseEventHandler, ReactNode } from "react";
import type { StreamSummary } from "../bindings/StreamSummary";
import { isAwaitingInput, nextMoveOf } from "../lib/tree";
import { MergeIcon, NoteIcon } from "./Icons";
import { StatusDot, StatusSpinner } from "./StatusDot";

export function StreamTreeLabel({
  summary,
  showNextAction,
  trainUp = false,
  trainDown = false,
  onClick,
  onContextMenu,
  children,
}: {
  summary: StreamSummary;
  showNextAction: boolean;
  trainUp?: boolean;
  trainDown?: boolean;
  onClick: MouseEventHandler<HTMLButtonElement>;
  onContextMenu?: MouseEventHandler<HTMLButtonElement>;
  children?: ReactNode;
}) {
  const { stream, status } = summary;
  const unread = status.unreadSources.length > 0;
  const activeYours = status.involvement === "yours" && status.snooze.effective === null;
  const awaitingInput = activeYours && isAwaitingInput(status);
  const needsYou = activeYours && status.group === "needs_you";
  const working = status.execution.some(({ state }) => state === "starting" || state === "working");
  const nextMove = nextMoveOf(summary);
  return (
    <button
      type="button"
      className="tree-label"
      aria-label={`${stream.title}${unread ? ", unread" : ""}${needsYou ? ", needs you" : ""}${working ? ", agent working" : ""}. ${nextMove ?? ""}`}
      title={`${unread ? "Unread · " : ""}${needsYou ? "Needs you · " : ""}${working ? "Agent working · " : ""}${nextMove ?? ""}`}
      onClick={onClick}
      onContextMenu={onContextMenu}
    >
      <span
        className={["tree-dot", trainUp && "tree-dot-train-up", trainDown && "tree-dot-train-down"]
          .filter(Boolean)
          .join(" ")}
      >
        {awaitingInput ? (
          <StatusDot tone="warning" pulse />
        ) : working ? (
          <StatusSpinner label="Agent working" />
        ) : needsYou ? (
          <StatusDot tone="warning" />
        ) : status.delivery === "merged" ? (
          <MergeIcon
            width={12}
            height={12}
            className="text-[var(--merged)]"
            role="img"
            aria-hidden={false}
            aria-label="PR merged"
          />
        ) : (
          <span className="tree-dot-empty" aria-hidden />
        )}
      </span>
      <span className="tree-text">
        <span className="truncate">{stream.title}</span>
        {showNextAction && nextMove !== null && (
          <span className="tree-next truncate">{nextMove}</span>
        )}
      </span>
      {stream.note !== null && (
        <span className="tree-note" title={stream.note.text}>
          <NoteIcon />
        </span>
      )}
      {children}
    </button>
  );
}
