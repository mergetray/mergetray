import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { ContextProposal } from "../bindings/ContextProposal";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { ErrorNotice } from "./ErrorNotice";
import { CloseIcon, UndoIcon } from "./Icons";

/** Who wrote an edit, as its tag reads: "AI · CLAUDE CODE". */
export function agentTag(detail: StreamDetail, sessionId: SessionId | null): string {
  const session = detail.sessions.find((item) => item.session.id === sessionId)?.session;
  return session === undefined ? "AI" : `AI · ${SESSION_PROVIDERS[session.provider].name}`;
}

/** The session that wrote an edit, by its title. */
export function sessionTitle(detail: StreamDetail, sessionId: SessionId | null): string | null {
  return detail.sessions.find((item) => item.session.id === sessionId)?.session.title ?? null;
}

const placeOf = (proposal: ContextProposal) => proposal.section ?? "the doc";

/**
 * Agents' edits to the context doc. They're already saved and highlighted;
 * Undo puts back what they replaced, and dismissing keeps them and clears the
 * highlight.
 */
export function ContextReview({
  detail,
  beforeDecide,
}: {
  detail: StreamDetail;
  /** Saves any typing first, so an edit is decided against what you wrote. */
  beforeDecide: () => void;
}) {
  const { proposals } = detail.context;
  const dispatch = useDispatch();
  if (proposals.length === 0) return null;
  const decide = (accept: boolean) => {
    beforeDecide();
    dispatch.mutate({
      type: accept ? "accept_context_edits" : "undo_context_edits",
      streamId: detail.summary.stream.id,
      proposalIds: proposals.map((proposal) => proposal.id),
    });
  };
  const several = proposals.length > 1;
  const names = [...new Set(proposals.map(placeOf))];
  return (
    <>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      <div className="rv-dock">
        <div className="rv-pill" role="region" aria-label="AI edits">
          <span className="rv-ic" aria-hidden="true">
            ✦
          </span>
          <span className="rv-t">
            <b>
              {several ? `${String(proposals.length)} AI edits` : `AI edited ${names.join("")}`}
            </b>
            {several && <span className="rv-secs">{names.join(", ")}</span>}
          </span>
          <button
            type="button"
            className="rv-b rv-undo"
            disabled={dispatch.isPending}
            onClick={() => {
              decide(false);
            }}
          >
            <UndoIcon width={14} height={14} />
            Undo
          </button>
          <button
            type="button"
            className="rv-x"
            aria-label="Dismiss"
            title="Dismiss"
            disabled={dispatch.isPending}
            onClick={() => {
              decide(true);
            }}
          >
            <CloseIcon width={12} height={12} />
          </button>
        </div>
      </div>
    </>
  );
}
