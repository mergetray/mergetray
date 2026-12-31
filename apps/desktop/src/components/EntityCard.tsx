import { createContext, useContext, type ReactNode } from "react";

import { useStreams } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { EntityRef } from "../lib/entityLinks";
import { isAwaitingInput, nextMoveOf } from "../lib/tree";
import { MergeIcon } from "./Icons";
import { StatusDot, StatusSpinner } from "./StatusDot";

/** How the window opens what a card names. Without it, cards are plain chips. */
export interface EntityOpeners {
  stream: (id: StreamId) => void;
}

const Openers = createContext<EntityOpeners | null>(null);
export const OpenEntity = Openers.Provider;

/**
 * A `mergetray://` link in an agent's Markdown, shown as a small card that
 * stays current and opens what it names.
 */
export function EntityCard({ entity, text }: { entity: EntityRef; text: string }) {
  const openers = useContext(Openers);
  if (openers === null)
    return (
      <span className="prose-stream" title={text}>
        {text}
      </span>
    );
  return (
    <StreamCard
      id={entity.id}
      text={text}
      onOpen={() => {
        openers.stream(entity.id);
      }}
    />
  );
}

function StreamCard({ id, text, onOpen }: { id: StreamId; text: string; onOpen: () => void }) {
  const streams = useStreams();
  const summary = streams.data?.find((candidate) => candidate.stream.id === id);
  if (summary === undefined && streams.data !== undefined)
    return (
      <span className="entity-card entity-card-gone" title="This stream was deleted">
        <span className="entity-card-title">{text}</span>
        <span className="entity-card-detail">Deleted</span>
      </span>
    );
  if (summary === undefined)
    return (
      <Card title={text} onOpen={onOpen}>
        <span className="entity-card-title">{text}</span>
      </Card>
    );
  const { stream, status } = summary;
  const archived = status.lifecycle.state === "done";
  const detail = archived ? "Archived" : nextMoveOf(summary);
  // The pull request's number, unless the next step already names it.
  const pull =
    status.pullRequest !== null && !namesPull(detail, status.pullRequest.number)
      ? status.pullRequest
      : null;
  return (
    <Card
      title={[stream.title, detail, pull && `#${pull.number}`].filter(Boolean).join(" · ")}
      archived={archived}
      onOpen={onOpen}
    >
      {!archived && <StreamMarker summary={summary} />}
      <span className="entity-card-title">{stream.title}</span>
      {detail !== null && <span className="entity-card-detail">{detail}</span>}
      {pull !== null && <span className="entity-card-pull">#{pull.number}</span>}
    </Card>
  );
}

/** Whether the text names `#number` itself, not a longer number like `#42` for 4. */
function namesPull(text: string | null, number: number): boolean {
  return text !== null && new RegExp(`#${String(number)}(?!\\d)`).test(text);
}

function Card({
  title,
  archived = false,
  onOpen,
  children,
}: {
  title: string;
  archived?: boolean;
  onOpen: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className={archived ? "entity-card entity-card-archived" : "entity-card"}
      title={`Open ${title}`}
      onClick={onOpen}
    >
      {children}
    </button>
  );
}

/** The sidebar's marker for the stream, when it has one. */
function StreamMarker({ summary }: { summary: StreamSummary }) {
  const { status } = summary;
  const yours = status.involvement === "yours" && status.snooze.effective === null;
  if (yours && isAwaitingInput(status)) return <StatusDot tone="warning" pulse />;
  if (status.execution.some(({ state }) => state === "starting" || state === "working"))
    return <StatusSpinner label="Agent working" />;
  if (yours && status.group === "needs_you") return <StatusDot tone="warning" />;
  if (status.delivery === "merged")
    return (
      <MergeIcon
        width={11}
        height={11}
        className="shrink-0 text-[var(--merged)]"
        role="img"
        aria-hidden={false}
        aria-label="PR merged"
      />
    );
  return null;
}
