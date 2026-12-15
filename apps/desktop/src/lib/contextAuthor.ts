import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { SESSION_PROVIDERS } from "./sessionProviders";

/** Who wrote an edit, as its tag reads: "AI · CLAUDE CODE". */
export function agentTag(detail: StreamDetail, sessionId: SessionId | null): string {
  const session = detail.sessions.find((item) => item.session.id === sessionId)?.session;
  return session === undefined ? "AI" : `AI · ${SESSION_PROVIDERS[session.provider].name}`;
}

/** The session that wrote an edit, by its title. */
export function sessionTitle(detail: StreamDetail, sessionId: SessionId | null): string | null {
  return detail.sessions.find((item) => item.session.id === sessionId)?.session.title ?? null;
}
