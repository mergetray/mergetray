import type { ReactNode } from "react";
import type { StreamId } from "../bindings/StreamId";
import { absoluteDate } from "../lib/format";
import { Button } from "./Button";

/** Shared run chrome for automation and workflow histories. */
export function RunPresentation({
  status,
  when,
  revision,
  model = null,
  streamId,
  streamTitle = null,
  onSelectStream,
  attention,
  actions,
  queuedAt,
  startedAt,
  finishedAt,
  children,
}: {
  status: ReactNode;
  when: string;
  revision: number;
  model?: string | null;
  streamId: StreamId | null;
  streamTitle?: string | null;
  onSelectStream: (id: StreamId) => void;
  attention: boolean;
  actions: ReactNode;
  queuedAt: number;
  startedAt: number | null;
  finishedAt: number | null;
  children: ReactNode;
}) {
  return (
    <li className={attention ? "automation-run automation-run-attention" : "automation-run"}>
      <div className="automation-run-heading">
        {status}
        <span>{when}</span>
        <span className="text-[var(--text-muted)]" title="The definition revision this run used">
          rev {revision}
        </span>
        {model !== null && <span className="text-[var(--text-muted)]">{model}</span>}
        <span className="grow" />
        {streamId !== null && (
          <Button
            variant="ghost"
            size="compact"
            {...(streamTitle === null ? {} : { title: streamTitle })}
            onClick={() => {
              onSelectStream(streamId);
            }}
          >
            {streamTitle ?? "Open stream"}
          </Button>
        )}
        {actions}
      </div>
      <p className="text-[var(--text-muted)]">
        Queued {absoluteDate(queuedAt)}
        {startedAt !== null && ` · Started ${absoluteDate(startedAt)}`}
        {finishedAt !== null && ` · Finished ${absoluteDate(finishedAt)}`}
      </p>
      {children}
    </li>
  );
}
