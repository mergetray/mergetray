import { useState } from "react";

import { apiErrorOf } from "../api";
import { useContextHistory, useDispatch } from "../api/queries";
import type { ContextVersion } from "../bindings/ContextVersion";
import type { ProposalStatus } from "../bindings/ProposalStatus";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { lineDiff } from "../lib/contextMerge";
import { absoluteDate, relativeTime } from "../lib/format";
import { Button } from "./Button";
import { agentTag, sessionTitle } from "../lib/contextAuthor";
import { ErrorNotice } from "./ErrorNotice";

/** Where an agent's edit stands with you, as a suffix. Seeing an edit accepts it, so that's no note. */
function reviewNote(review: ProposalStatus | null): string {
  switch (review) {
    case "pending":
      return ", not seen yet";
    case "accepted":
      return "";
    case "rejected":
      return ", undone by you";
    case null:
      return "";
  }
}

/** Who wrote a version, in a few words. */
function author(detail: StreamDetail, version: ContextVersion): string {
  if (version.actor === "agent")
    return `${agentTag(detail, version.sessionId).replace("AI · ", "")}${reviewNote(version.review)}`;
  return version.actor === "human" ? "You" : version.actor;
}

/**
 * The context doc's versions, newest first: who wrote each and why, and what
 * it changed from the one before. Restoring writes a new version; nothing is removed.
 */
export function ContextHistory({
  detail,
  onOpenSession,
}: {
  detail: StreamDetail;
  onOpenSession: (id: SessionId) => void;
}) {
  const history = useContextHistory(detail.summary.stream.id);
  const dispatch = useDispatch();
  const [chosen, setChosen] = useState<number | null>(null);
  if (history.isError) return <ErrorNotice error={apiErrorOf(history.error)} />;
  const versions = history.data ?? [];
  if (history.isPending) return <p className="ctx-history-empty">Loading history…</p>;
  if (versions.length === 0)
    return <p className="ctx-history-empty">No versions yet. Each saved change appears here.</p>;
  const selected = versions.find((version) => version.revision === chosen) ?? versions[0];
  if (selected === undefined) return null;
  const previous = versions.find((version) => version.revision < selected.revision);
  const current = detail.context.revision;
  return (
    <div className="ctx-history">
      <ol className="ctx-versions" aria-label="Versions">
        {versions.map((version) => (
          <li key={version.revision}>
            <button
              type="button"
              className="ctx-version"
              aria-current={version.revision === selected.revision}
              onClick={() => {
                setChosen(version.revision);
              }}
            >
              <span className="ctx-version-line">
                <span className="ctx-version-number">v{version.revision}</span>
                <span className="ctx-version-author">{author(detail, version)}</span>
                <span className="ctx-version-time" title={absoluteDate(version.createdAt)}>
                  {relativeTime(version.createdAt)}
                </span>
              </span>
              {(version.reason !== "" || version.sections.length > 0) && (
                <span className="ctx-version-reason">
                  {version.sections.length > 0 && <b>{version.sections.join(", ")}</b>}
                  {version.sections.length > 0 && version.reason !== "" && " · "}
                  {version.reason}
                </span>
              )}
            </button>
          </li>
        ))}
      </ol>
      <section className="ctx-version-detail" aria-label={`Version ${String(selected.revision)}`}>
        <div className="ctx-version-head">
          <span>
            Version {selected.revision}
            {previous === undefined
              ? " · the first"
              : ` · changes from version ${String(previous.revision)}`}
          </span>
          {selected.sessionId !== null && sessionTitle(detail, selected.sessionId) !== null && (
            <button
              type="button"
              className="ctx-link"
              onClick={() => {
                if (selected.sessionId !== null) onOpenSession(selected.sessionId);
              }}
            >
              {sessionTitle(detail, selected.sessionId)}
            </button>
          )}
          {selected.revision !== current && (
            <Button
              size="compact"
              loading={dispatch.isPending}
              onClick={() => {
                dispatch.mutate({
                  type: "restore_context_version",
                  streamId: detail.summary.stream.id,
                  revision: selected.revision,
                  baseRevision: current,
                });
              }}
            >
              Restore
            </Button>
          )}
        </div>
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        <pre className="ctx-diff">
          {lineDiff(previous?.markdown ?? "", selected.markdown).map((line, at) => (
            <div key={at} className={`ctx-diff-line ctx-diff-${line.kind}`}>
              <span className="ctx-diff-mark" aria-hidden="true">
                {line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "}
              </span>
              {line.text}
            </div>
          ))}
        </pre>
      </section>
    </div>
  );
}
