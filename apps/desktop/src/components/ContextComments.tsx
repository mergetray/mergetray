import { TextArea } from "./TextArea";
import { Select } from "./Select";
import { useEffect, useRef, useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { ContextComment } from "../bindings/ContextComment";
import type { ContextThread } from "../bindings/ContextThread";
import type { SessionId } from "../bindings/SessionId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { commentTree, type CommentNode } from "../lib/commentTree";
import { REACTIONS, quoteInDoc } from "../lib/contextComments";
import { setTask } from "../lib/markdownTasks";
import { absoluteDate, relativeTime } from "../lib/format";
import { Button } from "./Button";
import { agentTag, sessionTitle } from "../lib/contextAuthor";
import { ErrorNotice } from "./ErrorNotice";
import { MoreIcon } from "./Icons";
import { Menu } from "./Menu";
import { Prose } from "./Prose";

/** Text chosen in the doc to comment on. */
export interface QuoteDraft {
  quote: string;
  section: string | null;
}

/** The thread in focus, and where it was chosen: its highlight in the doc, or its quote here. */
export interface ActiveThread {
  id: string;
  from: "doc" | "list";
}

const HEADING = /^ {0,3}#{1,6}\s+(.*?)(?:\s+#+)?\s*$/;

/** The doc's headings, in order, for the composer's section picker. */
function headings(markdown: string): string[] {
  const names: string[] = [];
  for (const line of markdown.split("\n")) {
    const name = HEADING.exec(line)?.[1]?.trim();
    if (name !== undefined && name !== "" && !names.includes(name)) names.push(name);
  }
  return names;
}

/**
 * The talk about the context doc, under it: threads one level deep, from
 * people and agents. An inline thread quotes the text it's about, which the
 * doc highlights; every thread, inline or not, is here.
 */
export function ContextComments({
  detail,
  beforeComment,
  draft,
  onClearDraft,
  active,
  onActivate,
  onOpenSession,
}: {
  detail: StreamDetail;
  /** Saves any typing in the doc first, so a comment is checked against, and pinned to, the doc as shown. */
  beforeComment: () => Promise<void>;
  /** Text chosen in the doc for a new inline thread. */
  draft: QuoteDraft | null;
  onClearDraft: () => void;
  active: ActiveThread | null;
  onActivate: (thread: ActiveThread | null) => void;
  onOpenSession: (id: SessionId) => void;
}) {
  // Oldest thread first, with the composer under them, so what you post lands just above
  // where you wrote it and the page reads top to bottom. Replies inside a thread are oldest first too.
  const threads = detail.contextThreads;
  const open = threads.filter((thread) => thread.resolvedAt === null);
  const resolved = threads.filter((thread) => thread.resolvedAt !== null);
  const [showResolved, setShowResolved] = useState(false);
  // A highlight clicked in the doc brings its thread into view.
  useEffect(() => {
    if (active?.from !== "doc") return;
    document
      .getElementById(`ctx-thread-${active.id}`)
      ?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [active]);
  const thread = (item: ContextThread) => (
    <Thread
      key={item.id}
      detail={detail}
      thread={item}
      active={active?.id === item.id}
      onActivate={onActivate}
      onOpenSession={onOpenSession}
    />
  );
  return (
    <section className="cc" aria-label="Comments">
      <h2 className="cc-head">
        Comments
        {open.length > 0 && <span className="cc-count">{open.length}</span>}
      </h2>
      {/* Resolved threads fold away above the open ones, so the open threads always sit directly
          above the composer and a new one lands right where you wrote it. */}
      {resolved.length > 0 && (
        <button
          type="button"
          className="cc-folded"
          aria-expanded={showResolved}
          onClick={() => {
            setShowResolved(!showResolved);
          }}
        >
          {showResolved ? "Hide resolved" : `${String(resolved.length)} resolved`}
        </button>
      )}
      {showResolved && resolved.map(thread)}
      {open.map(thread)}
      {threads.length > 0 && <h3 className="cc-add-head">Add a comment</h3>}
      {/* Same place in the tree either way, so posting the first comment doesn't remount it. */}
      <Composer
        detail={detail}
        beforeComment={beforeComment}
        draft={draft}
        onClearDraft={onClearDraft}
      />
    </section>
  );
}

function Thread({
  detail,
  thread,
  active,
  onActivate,
  onOpenSession,
}: {
  detail: StreamDetail;
  thread: ContextThread;
  active: boolean;
  onActivate: (thread: ActiveThread | null) => void;
  onOpenSession: (id: SessionId) => void;
}) {
  const streamId = detail.summary.stream.id;
  const dispatch = useDispatch();
  const isResolved = thread.resolvedAt !== null;
  const root = commentTree(thread.comments);
  const detached =
    thread.quote !== null &&
    !quoteInDoc(detail.summary.stream.intent, thread.section, thread.quote);
  const resolvedBy =
    thread.resolvedBy === "agent" ? agentTag(detail, thread.resolvedSessionId) : "you";
  // A thread posted just now eases in; ones already there when the doc opens don't.
  const [arriving] = useState(() => justPosted(thread.comments[0]?.createdAt));
  return (
    <article
      id={`ctx-thread-${thread.id}`}
      className={[
        "cc-thread",
        active ? "cc-active" : "",
        isResolved ? "cc-resolved" : "",
        arriving ? "cc-arriving" : "",
      ].join(" ")}
    >
      {thread.quote !== null && (
        <div className="cc-quote-row">
          <button
            type="button"
            className={detached ? "cc-quote cc-quote-gone" : "cc-quote"}
            title={detached ? "This text is no longer in the doc" : "Show in the doc"}
            disabled={detached || isResolved}
            onClick={() => {
              onActivate({ id: thread.id, from: "list" });
            }}
          >
            {thread.quote}
          </button>
          {detached && <span className="cc-note">Quoted text changed</span>}
        </div>
      )}
      {root !== null && (
        <ol className="cc-comments">
          <Branch
            detail={detail}
            node={root}
            depth={0}
            parent={null}
            section={thread.quote === null ? thread.section : null}
            onOpenSession={onOpenSession}
          />
        </ol>
      )}
      <div className="cc-thread-foot">
        <button
          type="button"
          className="cc-action"
          disabled={dispatch.isPending}
          onClick={() => {
            if (!isResolved && active) onActivate(null);
            dispatch.mutate({
              type: "resolve_context_thread",
              streamId,
              threadId: thread.id,
              resolved: !isResolved,
            });
          }}
        >
          {isResolved ? "Reopen thread" : "Resolve thread"}
        </button>
        {isResolved && thread.resolvedAt !== null && (
          <span className="cc-note" title={absoluteDate(thread.resolvedAt)}>
            Resolved by {resolvedBy} {relativeTime(thread.resolvedAt)}
          </span>
        )}
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </article>
  );
}

/**
 * How many levels replies step in. Deeper replies stay at the last step and
 * say whom they answer, so a long exchange keeps a readable width.
 */
const MAX_INDENT = 4;

/** Who wrote a comment, as a reply names them. */
function authorOf(detail: StreamDetail, comment: ContextComment): string {
  return comment.actor === "agent" ? agentTag(detail, comment.sessionId) : "you";
}

/** Who wrote a comment, as a round mark beside it: the agent's sparkle, or the person's initial. */
function Avatar({ detail, comment }: { detail: StreamDetail; comment: ContextComment }) {
  const byAgent = comment.actor === "agent";
  return (
    <span
      className={[
        "cc-avatar",
        byAgent ? "cc-avatar-ai" : "",
        comment.deletedAt === null ? "" : "cc-avatar-gone",
      ].join(" ")}
      title={byAgent ? agentTag(detail, comment.sessionId) : "You"}
      aria-hidden="true"
    >
      {byAgent ? "✦" : "Y"}
    </span>
  );
}

/**
 * A comment and the replies under it. A line runs down from the comment's
 * avatar, and each reply joins it with a rounded elbow into its own avatar.
 * Past `MAX_INDENT` levels, replies stop stepping in and name whom they answer.
 */
function Branch({
  detail,
  node,
  depth,
  parent,
  section,
  onOpenSession,
}: {
  detail: StreamDetail;
  node: CommentNode;
  depth: number;
  /** The comment this one answers, named when the replies no longer step in. */
  parent: ContextComment | null;
  /** The section the thread is about, shown on its first comment. */
  section: string | null;
  onOpenSession: (id: SessionId) => void;
}) {
  const [replying, setReplying] = useState(false);
  const [folded, setFolded] = useState(false);
  const { comment, children, replies } = node;
  const steps = depth < MAX_INDENT;
  const count = `${String(replies)} ${replies === 1 ? "reply" : "replies"}`;
  // A reply posted just now eases in (a new thread eases in as a whole).
  const [arriving] = useState(() => comment.parentId !== null && justPosted(comment.createdAt));
  return (
    <li className={arriving ? "cc-node cc-arriving" : "cc-node"}>
      <div className="cc-row">
        <Avatar detail={detail} comment={comment} />
        <div className="cc-main">
          <Comment
            detail={detail}
            comment={comment}
            section={section}
            answering={parent !== null && depth > MAX_INDENT ? authorOf(detail, parent) : null}
            onReply={
              comment.deletedAt === null
                ? () => {
                    setReplying(true);
                  }
                : null
            }
            fold={
              children.length > 0
                ? {
                    label: folded ? `Show ${count}` : "Hide replies",
                    folded,
                    onToggle: () => {
                      setFolded(!folded);
                    },
                  }
                : null
            }
            onOpenSession={onOpenSession}
          />
          {replying && (
            <ReplyForm
              detail={detail}
              replyTo={comment}
              onDone={() => {
                setReplying(false);
                setFolded(false);
              }}
            />
          )}
        </div>
      </div>
      {children.length > 0 && !folded && (
        <ol className={steps ? "cc-children" : "cc-children cc-flat"}>
          {children.map((child) => (
            <Branch
              key={child.comment.id}
              detail={detail}
              node={child}
              depth={depth + 1}
              parent={comment}
              section={null}
              onOpenSession={onOpenSession}
            />
          ))}
        </ol>
      )}
    </li>
  );
}

function Comment({
  detail,
  comment,
  section,
  answering,
  onReply,
  fold,
  onOpenSession,
}: {
  detail: StreamDetail;
  comment: ContextComment;
  /** The section the thread is about, shown on its first comment. */
  section: string | null;
  /** Whom it answers, when its replies no longer step in. */
  answering: string | null;
  /** Open a reply to this comment; null when it can't be answered. */
  onReply: (() => void) | null;
  /** Hide or show the replies under it; null without any. */
  fold: { label: string; folded: boolean; onToggle: () => void } | null;
  onOpenSession: (id: SessionId) => void;
}) {
  const streamId = detail.summary.stream.id;
  const [editing, setEditing] = useState(false);
  const dispatch = useDispatch();
  const check = useDispatch();
  const current = detail.context.revision;
  const byAgent = comment.actor === "agent";
  const session = byAgent ? sessionTitle(detail, comment.sessionId) : null;
  const deleted = comment.deletedAt !== null;
  const menu = deleted
    ? []
    : [
        ...(byAgent
          ? []
          : [
              {
                label: "Edit",
                onSelect: () => {
                  setEditing(true);
                },
              },
            ]),
        {
          label: "Delete",
          onSelect: () => {
            dispatch.mutate({ type: "delete_context_comment", streamId, commentId: comment.id });
          },
        },
      ];
  return (
    <div className="cc-comment">
      <div className={deleted ? "cc-bubble cc-bubble-gone" : "cc-bubble"}>
        {deleted ? (
          <p className="cc-deleted">Comment deleted</p>
        ) : (
          <>
            <div className="cc-meta">
              {byAgent ? (
                <>
                  <span className="tag-ai">{agentTag(detail, comment.sessionId)}</span>
                  {session !== null && comment.sessionId !== null && (
                    <button
                      type="button"
                      className="ctx-link cc-session"
                      onClick={() => {
                        if (comment.sessionId !== null) onOpenSession(comment.sessionId);
                      }}
                    >
                      {session}
                    </button>
                  )}
                </>
              ) : (
                <span className="cc-author">You</span>
              )}
              {section !== null && <span className="cc-section">on {section}</span>}
              {answering !== null && <span className="cc-answering">replying to {answering}</span>}
              {menu.length > 0 && (
                <span className="cc-menu">
                  <Menu
                    label="More"
                    title="More"
                    icon={<MoreIcon className="size-3.5" />}
                    items={menu}
                    variant="ghost"
                    size="micro"
                    align="end"
                  />
                </span>
              )}
            </div>
            {editing ? (
              <EditForm
                detail={detail}
                comment={comment}
                onDone={() => {
                  setEditing(false);
                }}
              />
            ) : (
              <div className="cc-body">
                <Prose
                  text={comment.body}
                  onTask={
                    check.isPending
                      ? null
                      : (task, checked) => {
                          const body = setTask(comment.body, task, checked);
                          if (body === null) return;
                          check.mutate({
                            type: "check_context_comment_tasks",
                            streamId,
                            commentId: comment.id,
                            base: comment.body,
                            body,
                          });
                        }
                  }
                />
                {check.isError && <ErrorNotice error={apiErrorOf(check.error)} />}
              </div>
            )}
          </>
        )}
      </div>
      {!editing && (
        <div className="cc-comment-actions">
          {onReply !== null && (
            <button type="button" className="cc-action" onClick={onReply}>
              Reply
            </button>
          )}
          {fold !== null && (
            <button
              type="button"
              className={fold.folded ? "cc-action cc-unfold" : "cc-action"}
              aria-expanded={!fold.folded}
              onClick={fold.onToggle}
            >
              {fold.label}
            </button>
          )}
          <span className="cc-time" title={absoluteDate(comment.createdAt)}>
            {relativeTime(comment.createdAt)}
            {comment.editedAt !== null && !deleted && " · edited"}
          </span>
          <span
            className="cc-version"
            title={
              comment.revision === current
                ? `Written on version ${String(comment.revision)}, the doc as it is now`
                : `Written on version ${String(comment.revision)}; the doc is now version ${String(current)}`
            }
          >
            v{comment.revision}
          </span>
          {!deleted && <Reactions detail={detail} comment={comment} />}
        </div>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}

function Reactions({ detail, comment }: { detail: StreamDetail; comment: ContextComment }) {
  const streamId = detail.summary.stream.id;
  const [picking, setPicking] = useState(false);
  const dispatch = useDispatch();
  const react = (emoji: string, add: boolean) => {
    setPicking(false);
    dispatch.mutate({
      type: "react_to_context_comment",
      streamId,
      commentId: comment.id,
      emoji,
      add,
    });
  };
  const given = REACTIONS.flatMap((emoji) => {
    const from = comment.reactions.filter((reaction) => reaction.emoji === emoji);
    return from.length === 0 ? [] : [{ emoji, from }];
  });
  return (
    <div className="cc-reactions">
      {given.map(({ emoji, from }) => {
        const mine = from.some((reaction) => reaction.actor === "human");
        const who = from.map((reaction) =>
          reaction.actor === "human" ? "You" : agentTag(detail, reaction.sessionId),
        );
        return (
          <button
            key={emoji}
            type="button"
            className={mine ? "cc-reaction cc-mine" : "cc-reaction"}
            aria-pressed={mine}
            title={who.join(", ")}
            disabled={dispatch.isPending}
            onClick={() => {
              react(emoji, !mine);
            }}
          >
            {emoji} <span>{from.length}</span>
          </button>
        );
      })}
      {picking ? (
        <span className="cc-palette" role="group" aria-label="React">
          {REACTIONS.map((emoji) => (
            <button
              key={emoji}
              type="button"
              className="cc-reaction"
              onClick={() => {
                const mine = comment.reactions.some(
                  (reaction) => reaction.emoji === emoji && reaction.actor === "human",
                );
                react(emoji, !mine);
              }}
            >
              {emoji}
            </button>
          ))}
        </span>
      ) : (
        <button
          type="button"
          className="cc-reaction cc-add"
          aria-label="Add a reaction"
          title="Add a reaction"
          onClick={() => {
            setPicking(true);
          }}
        >
          +
        </button>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}

/** A text box that grows with what's typed; ⌘↩ submits its form. */
function Field({
  value,
  onChange,
  label,
  placeholder,
  autoFocus = false,
  onEscape,
}: {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder: string;
  autoFocus?: boolean;
  onEscape?: (() => void) | undefined;
}) {
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const field = input.current;
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${String(field.scrollHeight)}px`;
  }, [value]);
  return (
    <TextArea
      inputRef={input}
      className="cc-field"
      label={label}
      placeholder={placeholder}
      rows={1}
      value={value}
      autoFocus={autoFocus}
      onChange={onChange}
      onKeyDown={(event) => {
        if (event.key === "Escape" && onEscape) {
          event.preventDefault();
          onEscape();
        }
      }}
    />
  );
}

function Composer({
  detail,
  beforeComment,
  draft,
  onClearDraft,
}: {
  detail: StreamDetail;
  beforeComment: () => Promise<void>;
  draft: QuoteDraft | null;
  onClearDraft: () => void;
}) {
  const streamId = detail.summary.stream.id;
  const [body, setBody] = useState("");
  const [section, setSection] = useState("");
  const dispatch = useDispatch();
  const form = useRef<HTMLFormElement>(null);
  // From submit until the comment is posted, including the wait for the doc to save. The ref
  // turns away a second ⌘↩ before the state re-renders the button disabled.
  const submitting = useRef(false);
  const [posting, setPosting] = useState(false);
  // Choosing text to comment on brings the composer into view, ready to type.
  useEffect(() => {
    if (draft === null) return;
    form.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
    form.current?.querySelector("textarea")?.focus({ preventScroll: true });
  }, [draft]);
  const names = headings(detail.summary.stream.intent);
  const chosen = names.includes(section) ? section : "";
  return (
    <form
      ref={form}
      className="cc-compose"
      onSubmit={(event) => {
        event.preventDefault();
        if (body.trim() === "" || submitting.current) return;
        submitting.current = true;
        setPosting(true);
        const post = async () => {
          await beforeComment();
          await dispatch.mutateAsync({
            type: "add_context_comment",
            streamId,
            replyTo: null,
            section: draft !== null ? draft.section : chosen === "" ? null : chosen,
            quote: draft?.quote ?? null,
            body,
          });
          setBody("");
          onClearDraft();
        };
        // A failure shows through `dispatch`; the text stays to try again.
        void post()
          .catch(() => undefined)
          .finally(() => {
            submitting.current = false;
            setPosting(false);
          });
      }}
    >
      {draft !== null && (
        <div className="cc-quote-row">
          <span className="cc-quote cc-quote-draft">{draft.quote}</span>
          <button
            type="button"
            className="cc-action"
            aria-label="Don't quote this"
            title="Don't quote this"
            onClick={onClearDraft}
          >
            ✕
          </button>
        </div>
      )}
      <Field
        value={body}
        onChange={setBody}
        label="Comment"
        placeholder={draft !== null ? "Comment on this text…" : "Comment on the doc…"}
        onEscape={draft !== null ? onClearDraft : undefined}
      />
      <div className="cc-compose-foot">
        {draft === null && names.length > 0 && (
          <div className="mr-auto">
            <Select
              label="Section"
              value={chosen}
              onChange={setSection}
              options={[
                { value: "", label: "Whole doc" },
                ...names.map((name) => ({ value: name, label: name })),
              ]}
            />
          </div>
        )}
        <Button
          type="submit"
          variant="outline"
          size="large"
          disabled={body.trim() === "" || posting}
        >
          Comment
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </form>
  );
}

function ReplyForm({
  detail,
  replyTo,
  onDone,
}: {
  detail: StreamDetail;
  /** The comment being answered. */
  replyTo: ContextComment;
  onDone: () => void;
}) {
  const [body, setBody] = useState("");
  const dispatch = useDispatch();
  return (
    <form
      className="cc-reply"
      onSubmit={(event) => {
        event.preventDefault();
        if (body.trim() === "") return;
        dispatch.mutate(
          {
            type: "add_context_comment",
            streamId: detail.summary.stream.id,
            replyTo: replyTo.id,
            section: null,
            quote: null,
            body,
          },
          { onSuccess: onDone },
        );
      }}
    >
      <Field
        value={body}
        onChange={setBody}
        label="Reply"
        placeholder={`Reply to ${authorOf(detail, replyTo)}…`}
        autoFocus
        onEscape={onDone}
      />
      <div className="cc-compose-foot">
        <Button variant="ghost" size="standard" onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" size="standard" disabled={body.trim() === "" || dispatch.isPending}>
          Reply
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </form>
  );
}

function EditForm({
  detail,
  comment,
  onDone,
}: {
  detail: StreamDetail;
  comment: ContextComment;
  onDone: () => void;
}) {
  // The text the edit starts from, kept as the form opened: saving refuses
  // if the comment changed since, rather than undoing that change.
  const [base] = useState(comment.body);
  const [body, setBody] = useState(base);
  const dispatch = useDispatch();
  return (
    <form
      className="cc-reply"
      onSubmit={(event) => {
        event.preventDefault();
        if (body.trim() === base) {
          onDone();
          return;
        }
        dispatch.mutate(
          {
            type: "edit_context_comment",
            streamId: detail.summary.stream.id,
            commentId: comment.id,
            base,
            body,
          },
          { onSuccess: onDone },
        );
      }}
    >
      <Field
        value={body}
        onChange={setBody}
        label="Edit comment"
        placeholder=""
        autoFocus
        onEscape={onDone}
      />
      <div className="cc-compose-foot">
        <Button variant="ghost" size="standard" onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" size="standard" disabled={body.trim() === "" || dispatch.isPending}>
          Save
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </form>
  );
}

/** Written in the last few seconds: new to whoever is looking, so it animates in. */
function justPosted(createdAt: number | undefined): boolean {
  return createdAt !== undefined && Date.now() - createdAt < 4000;
}
