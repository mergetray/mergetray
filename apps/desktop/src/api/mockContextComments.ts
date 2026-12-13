/**
 * Comments on the context doc for the browser mock. The core is the source of
 * truth (`crates/core/src/context_comments.rs`); this keeps the same shapes and
 * refusals so threads, replies, reactions and resolving can be clicked through.
 */
import type { ActorKind } from "../bindings/ActorKind";
import type { ContextComment } from "../bindings/ContextComment";
import type { ContextThread } from "../bindings/ContextThread";
import type { SessionId } from "../bindings/SessionId";
import type { Stream } from "../bindings/Stream";
import type { StreamId } from "../bindings/StreamId";
import type { FailWith } from "./backend";

import { REACTIONS, quoteInDoc } from "../lib/contextComments";

const CHANGED_SINCE = {
  kind: "invalid",
  message:
    "That comment has changed since you read it. Read it again and make your change to what it says now.",
} as const;
const HEADING = /^ {0,3}#{1,6}\s+(.*?)\s*#*\s*$/;

interface Stored extends ContextComment {
  streamId: StreamId;
  section: string | null;
  quote: string | null;
  resolvedAt: number | null;
  resolvedBy: ActorKind | null;
  resolvedSessionId: SessionId | null;
}

interface Author {
  actor: ActorKind;
  sessionId: SessionId | null;
}

/** Each heading and the text under it, up to the next heading. */
function sections(doc: string): { heading: string; body: string }[] {
  const out: { heading: string; lines: string[] }[] = [];
  for (const line of doc.split("\n")) {
    const heading = HEADING.exec(line);
    if (heading) out.push({ heading: heading[1] ?? "", lines: [] });
    else out.at(-1)?.lines.push(line);
  }
  return out.map(({ heading, lines }) => ({ heading, body: lines.join("\n").trim() }));
}

export function mockContextComments(fail: FailWith) {
  const comments: Stored[] = [];

  const find = (streamId: StreamId, id: string): Stored => {
    const comment = comments.find((item) => item.id === id);
    if (comment === undefined)
      return fail({ kind: "not_found", message: `comment ${id} does not exist` });
    if (comment.streamId !== streamId)
      fail({ kind: "invalid", message: "That comment is on another stream." });
    return comment;
  };
  const rootOf = (streamId: StreamId, id: string): Stored => {
    const comment = find(streamId, id);
    const root = comment.threadId === comment.id ? comment : find(streamId, comment.threadId);
    if (!comments.some((item) => item.threadId === root.id && item.deletedAt === null))
      fail({ kind: "invalid", message: "That thread was deleted." });
    return root;
  };
  const checked = (body: string) => {
    const text = body.trim();
    if (text === "") fail({ kind: "invalid", message: "Write a comment first." });
    if (text.length > 20_000)
      fail({ kind: "invalid", message: "A comment can be at most 20000 characters." });
    return text;
  };
  const heading = (doc: string, name: string) => {
    const all = sections(doc);
    const found = all.find((s) => s.heading.toLowerCase() === name.trim().toLowerCase());
    if (found === undefined)
      return fail({
        kind: "invalid",
        message: `No section named "${name.trim()}". Sections: ${all.length === 0 ? "none yet" : all.map((s) => s.heading).join(", ")}.`,
      });
    return found;
  };

  return {
    threads(streamId: StreamId): ContextThread[] {
      const threads: ContextThread[] = [];
      for (const comment of comments) {
        if (comment.streamId !== streamId) continue;
        const { section, quote, resolvedAt, resolvedBy, resolvedSessionId } = comment;
        const copy: ContextComment = {
          id: comment.id,
          threadId: comment.threadId,
          actor: comment.actor,
          sessionId: comment.sessionId,
          revision: comment.revision,
          body: comment.body,
          createdAt: comment.createdAt,
          editedAt: comment.editedAt,
          deletedAt: comment.deletedAt,
          parentId: comment.parentId,
          reactions: [...comment.reactions],
        };
        if (comment.id === comment.threadId)
          threads.push({
            id: comment.id,
            section,
            quote,
            resolvedAt,
            resolvedBy,
            resolvedSessionId,
            comments: [copy],
          });
        else threads.find((thread) => thread.id === comment.threadId)?.comments.push(copy);
      }
      // A deleted comment stays while a reply under it does, as in the core.
      for (const thread of threads) {
        const needed = new Set<string>();
        const kept = new Set<string>();
        for (const c of [...thread.comments].reverse())
          if (c.deletedAt === null || needed.has(c.id)) {
            kept.add(c.id);
            if (c.parentId !== null) needed.add(c.parentId);
          }
        thread.comments = thread.comments.filter((c) => kept.has(c.id));
      }
      return threads.filter((thread) => thread.comments.length > 0);
    },
    add(
      stream: Stream,
      revision: number,
      author: Author,
      /** The comment answered, at any depth; null starts a thread. */
      replyTo: string | null,
      section: string | null,
      quote: string | null,
      body: string,
      now: number,
    ): Stored & { reopened: boolean } {
      const text = checked(body);
      const id: string = crypto.randomUUID();
      let thread = id;
      let named: string | null = null;
      let quoted: string | null = null;
      let reopened = false;
      if (replyTo !== null) {
        if (section !== null || quote !== null)
          fail({
            kind: "invalid",
            message: "A reply belongs to its thread's section and quote; leave them out.",
          });
        if (find(stream.id, replyTo).deletedAt !== null)
          fail({
            kind: "invalid",
            message: "That comment was deleted; reply to another in its thread.",
          });
        const root = rootOf(stream.id, replyTo);
        reopened = root.resolvedAt !== null;
        root.resolvedAt = null;
        root.resolvedBy = null;
        root.resolvedSessionId = null;
        thread = root.id;
        named = root.section;
      } else {
        if (section !== null && section.trim() !== "")
          named = heading(stream.intent, section).heading;
        if (quote !== null) {
          quoted = quote
            .split(/\s+/)
            .filter((w) => w !== "")
            .join(" ");
          if (!quoteInDoc(stream.intent, named, quoted))
            fail({
              kind: "invalid",
              message: `"${quoted}" isn't in ${named ?? "the doc"}.`,
            });
        }
      }
      const comment: Stored = {
        id,
        threadId: thread,
        parentId: replyTo,
        streamId: stream.id,
        actor: author.actor,
        sessionId: author.sessionId,
        revision,
        body: text,
        createdAt: now,
        editedAt: null,
        deletedAt: null,
        reactions: [],
        section: thread === id ? named : null,
        quote: quoted,
        resolvedAt: null,
        resolvedBy: null,
        resolvedSessionId: null,
      };
      comments.push(comment);
      return { ...comment, section: named, reopened };
    },
    edit(streamId: StreamId, id: string, base: string | null, body: string, now: number) {
      const text = checked(body);
      const comment = find(streamId, id);
      if (comment.deletedAt !== null)
        fail({ kind: "invalid", message: "That comment was deleted." });
      if (comment.actor !== "human")
        fail({ kind: "invalid", message: "You can only edit your own comments." });
      if (base !== null && base !== comment.body) fail(CHANGED_SINCE);
      if (comment.body === text) fail({ kind: "invalid", message: "The edit changes nothing." });
      comment.body = text;
      comment.editedAt = now;
    },
    /** Tick or untick boxes: only the marks inside `[ ]` may change. */
    check(streamId: StreamId, id: string, base: string, body: string) {
      const comment = find(streamId, id);
      if (comment.deletedAt !== null)
        fail({ kind: "invalid", message: "That comment was deleted." });
      if (base !== comment.body) fail(CHANGED_SINCE);
      if (comment.body === body) fail({ kind: "invalid", message: "That changes nothing." });
      const before = comment.body;
      const mark = /^[ xX]$/;
      let boxesOnly = before.length === body.length;
      for (let at = 0; boxesOnly && at < before.length; at += 1) {
        const old = before.charAt(at);
        const next = body.charAt(at);
        boxesOnly =
          old === next ||
          (mark.test(old) &&
            mark.test(next) &&
            before.charAt(at - 1) === "[" &&
            before.charAt(at + 1) === "]");
      }
      if (!boxesOnly)
        fail({
          kind: "invalid",
          message: "You can only tick or untick task boxes in that comment.",
        });
      comment.body = body;
    },
    remove(streamId: StreamId, id: string, now: number) {
      const comment = find(streamId, id);
      if (comment.deletedAt !== null)
        fail({ kind: "invalid", message: "That comment was already deleted." });
      comment.body = "";
      comment.deletedAt = now;
      comment.reactions = [];
    },
    react(streamId: StreamId, id: string, author: Author, emoji: string, add: boolean) {
      if (!REACTIONS.some((known) => known === emoji))
        fail({ kind: "invalid", message: `React with one of ${REACTIONS.join(" ")}.` });
      const comment = find(streamId, id);
      if (comment.deletedAt !== null)
        fail({ kind: "invalid", message: "That comment was deleted." });
      const mine = (r: ContextComment["reactions"][number]) =>
        r.emoji === emoji && r.actor === author.actor && r.sessionId === author.sessionId;
      const had = comment.reactions.some(mine);
      comment.reactions = comment.reactions.filter((r) => !mine(r));
      if (add) comment.reactions.push({ emoji, ...author });
      // Whether anything changed: a repeat records no event.
      return had !== add;
    },
    resolve(streamId: StreamId, id: string, author: Author, resolved: boolean, now: number) {
      const root = rootOf(streamId, id);
      if (resolved && root.resolvedAt !== null)
        fail({ kind: "invalid", message: "That thread is already resolved." });
      if (!resolved && root.resolvedAt === null)
        fail({ kind: "invalid", message: "That thread is open." });
      root.resolvedAt = resolved ? now : null;
      root.resolvedBy = resolved ? author.actor : null;
      root.resolvedSessionId = resolved ? author.sessionId : null;
      return root.id;
    },
  };
}
