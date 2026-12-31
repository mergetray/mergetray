import type { MouseEventHandler, ReactNode } from "react";
import type { StreamSummary } from "../bindings/StreamSummary";
import { isAwaitingInput, nextMoveOf } from "../lib/tree";
import { MergeIcon, NoteIcon, PinIcon } from "./Icons";
import { StatusDot, StatusSpinner } from "./StatusDot";

export function StreamTreeLabel({
  summary,
  showNextAction,
  showPin = true,
  trainUp = false,
  trainDown = false,
  deviceLabel = null,
  offlineDevice = null,
  onClick,
  onContextMenu,
  children,
}: {
  summary: StreamSummary;
  showNextAction: boolean;
  /** Show a pin marker on pinned rows; suppressed inside the Pinned group. */
  showPin?: boolean;
  trainUp?: boolean;
  trainDown?: boolean;
  /** Small device tag for non-local streams; null for local streams. */
  deviceLabel?: string | null;
  /** Host name when this stream's machine is offline; null otherwise. */
  offlineDevice?: string | null;
  onClick: MouseEventHandler<HTMLButtonElement>;
  onContextMenu?: MouseEventHandler<HTMLButtonElement>;
  children?: ReactNode;
}) {
  const { stream, status } = summary;
  const offline = offlineDevice !== null;
  const offlineLabel = offline ? `${offlineDevice} is offline` : null;
  const unread = !offline && status.unreadSources.length > 0;
  const activeYours =
    !offline && status.involvement === "yours" && status.snooze.effective === null;
  const awaitingInput = activeYours && isAwaitingInput(status);
  const needsYou = activeYours && status.group === "needs_you";
  const working =
    !offline && status.execution.some(({ state }) => state === "starting" || state === "working");
  const nextMove = offline ? null : nextMoveOf(summary);
  const detailText = offlineLabel ?? nextMove ?? "";
  return (
    <button
      type="button"
      className="tree-label"
      aria-label={`${stream.title}${stream.pinnedAt !== null ? ", pinned" : ""}${deviceLabel !== null ? `, on ${deviceLabel}` : ""}${unread ? ", unread" : ""}${needsYou ? ", needs you" : ""}${working ? ", agent working" : ""}. ${detailText}`}
      title={`${deviceLabel !== null ? `${deviceLabel} · ` : ""}${unread ? "Unread · " : ""}${needsYou ? "Needs you · " : ""}${working ? "Agent working · " : ""}${detailText}`}
      onClick={onClick}
      onContextMenu={onContextMenu}
    >
      <span
        className={["tree-dot", trainUp && "tree-dot-train-up", trainDown && "tree-dot-train-down"]
          .filter(Boolean)
          .join(" ")}
      >
        {offline ? (
          <span className="tree-dot-empty" aria-hidden />
        ) : awaitingInput ? (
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
        {offlineLabel !== null ? (
          <span className="tree-next tree-offline truncate">{offlineLabel}</span>
        ) : (
          showNextAction &&
          nextMove !== null && <span className="tree-next truncate">{nextMove}</span>
        )}
      </span>
      {deviceLabel !== null && (
        <span className="tree-device" title={offlineLabel ?? `On ${deviceLabel}`}>
          {deviceLabel}
        </span>
      )}
      {showPin && stream.pinnedAt !== null && (
        <span className="tree-pin" title="Pinned">
          <PinIcon />
        </span>
      )}
      {stream.note !== null && (
        <span className="tree-note" title={stream.note.text}>
          <NoteIcon />
        </span>
      )}
      {children}
    </button>
  );
}
