import type { StreamId } from "../bindings/StreamId";

/**
 * Things an agent can cite in its Markdown with a `mergetray://` link, which
 * chats show as cards (`components/EntityCard.tsx`). The core opens the same
 * links from outside the app (`crates/core/src/links.rs`).
 *
 * To add sessions, pull requests, or workflows: make `EntityRef` a union
 * tagged by `kind`, parse the new verb in `entityLink`, and switch on `kind`
 * in `EntityCard` to give it a card.
 */
export interface EntityRef {
  kind: "stream";
  id: StreamId;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const LINK = /^mergetray:\/\/([a-z-]+)\/([^/?#\s]+)\/?$/i;

/** What a `mergetray://` link names, or null when it names nothing a card shows. */
export function entityLink(href: string): EntityRef | null {
  const match = LINK.exec(href.trim());
  if (match === null) return null;
  const [, verb = "", id = ""] = match;
  switch (verb.toLowerCase()) {
    case "stream":
      return UUID.test(id) ? { kind: "stream", id: id.toLowerCase() } : null;
    default:
      return null;
  }
}

export function streamLink(id: StreamId): string {
  return `mergetray://stream/${id}`;
}
