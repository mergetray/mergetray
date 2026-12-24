import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import type { SessionProvider } from "../bindings/SessionProvider";
import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { CodeComment } from "../bindings/CodeComment";
import type { CodeReply } from "../bindings/CodeReply";
import type { CommentAuthor } from "../bindings/CommentAuthor";
import type { CommentSeverity } from "../bindings/CommentSeverity";
import { COMMENT_SEVERITY } from "../lib/commentSeverity";
import { githubMarkdown } from "../lib/githubMarkdown";
import { plainText } from "../lib/markdown";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import type { SessionId } from "../bindings/SessionId";
import type { CommentSide } from "../bindings/CommentSide";
import type { ReviewCommentId } from "../bindings/ReviewCommentId";
import type { ReviewReplyId } from "../bindings/ReviewReplyId";
import type { StreamId } from "../bindings/StreamId";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { GitHubProse } from "./GitHubProse";

/** Open the session that wrote an agent comment or reply. */
export const OpenCommentSession = createContext<((id: SessionId) => void) | null>(null);

/** The stream whose diff the comments are on. */
const Stream = createContext<StreamId | null>(null);

interface ThreadDraft {
  reply: string;
  edit: { replyId: ReviewReplyId | null; body: string } | null;
}
const ThreadDrafts = createContext<Map<ReviewCommentId, ThreadDraft> | null>(null);

/** Drafts outlive the virtualized rows, including when context repartitions them. */
export function CommentStream({ streamId, children }: { streamId: StreamId; children: ReactNode }) {
  const [drafts] = useState(() => new Map<ReviewCommentId, ThreadDraft>());
  return (
    <Stream.Provider value={streamId}>
      <ThreadDrafts.Provider value={drafts}>{children}</ThreadDrafts.Provider>
    </Stream.Provider>
  );
}

/** Providers by the session that wrote a comment. */
export const CommentAgents = createContext<ReadonlyMap<string, SessionProvider>>(new Map());

/**
 * Runs a comment action through the shared dispatch and refresh path.
 * `failed` lets a thread undo what it did on screen before asking.
 */
function useCommentAction() {
  const dispatch = useDispatch();
  const run = (
    action: Action,
    { done, failed }: { done?: (outcome: ActionOutcome) => void; failed?: () => void } = {},
  ) => {
    dispatch.mutate(action, {
      onSuccess: (outcome) => {
        done?.(outcome);
      },
      onError: () => {
        failed?.();
      },
    });
  };
  return {
    run,
    busy: dispatch.isPending,
    replying: dispatch.isPending && dispatch.variables.type === "reply_to_review_comment",
    syncing: dispatch.isPending && dispatch.variables.type === "sync_review_comments_to_github",
    error: dispatch.isError ? dispatch.error : null,
  };
}

function useAuthorName() {
  const agents = useContext(CommentAgents);
  return (author: CommentAuthor) => {
    if (author.type === "person") return "You";
    if (author.type === "github") return `@${author.login}`;
    const provider = agents.get(author.sessionId);
    return provider === undefined ? "Agent" : SESSION_PROVIDERS[provider].name;
  };
}

/** Where a new comment goes: a line on one side of a file's diff. */
export interface CommentDraft {
  path: string;
  side: CommentSide;
  line: number;
  lineText: string;
  body: string;
}

// The website's demo opens comments a little slower, so a viewer can follow.
const OPEN_MS = WEBSITE_DEMO ? 360 : 220;
const FADE_MS = WEBSITE_DEMO ? 240 : 180;
/** A comment or reply this new opens in when it first shows: as an agent posts it, or soon after. */
const ARRIVING_MS = 15_000;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Comments posted from the composer: they take its place rather than opening in. */
const replacing = new Set<string>();

/** Whether a comment or reply just arrived, so it should open in. */
const arriving = (id: string, createdAt: number) =>
  !replacing.has(id) && Date.now() - createdAt < ARRIVING_MS;

/**
 * On the website's demo, when a thread settles (resolved or won't fix) it
 * shrinks to its one-line summary, or grows back when it reopens, instead of
 * snapping to the new height; the new content fades in as it goes.
 *
 * The height before the change comes from a ResizeObserver, so renders that
 * don't settle the thread never force a layout.
 */
function useSettle(ref: RefObject<HTMLDivElement | null>, done: boolean) {
  const height = useRef<number | null>(null);
  const was = useRef(done);
  useEffect(() => {
    const element = ref.current;
    if (!WEBSITE_DEMO || !element) return;
    const observer = new ResizeObserver(([entry]) => {
      const box = entry?.borderBoxSize[0];
      if (box) height.current = box.blockSize;
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [ref]);
  useLayoutEffect(() => {
    if (was.current === done) return;
    was.current = done;
    const element = ref.current;
    const before = height.current;
    if (!WEBSITE_DEMO || !element || before === null || reducedMotion()) return;
    const after = element.offsetHeight;
    element.animate([{ height: `${String(before)}px` }, { height: `${String(after)}px` }], {
      duration: OPEN_MS,
      easing: "cubic-bezier(.2,.8,.2,1)",
    });
    element.firstElementChild?.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: FADE_MS,
      easing: "ease-out",
    });
  }, [done, ref]);
}

/**
 * A space that opens to its content's height, then fades the content in
 * (when `opens`); `close` fades it out, then collapses it, then calls `done`.
 * `restore` puts it back if what it was closing for didn't happen.
 */
function useReveal(opens: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const closing = useRef(false);
  useLayoutEffect(() => {
    const element = ref.current;
    const content = element?.firstElementChild;
    if (!opens || !element || !content || reducedMotion()) return;
    const opening = element.animate(
      [{ height: "0px" }, { height: `${String(element.offsetHeight)}px` }],
      { duration: OPEN_MS, easing: "cubic-bezier(.2,.8,.2,1)" },
    );
    const fading = content.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: FADE_MS,
      delay: OPEN_MS - 40,
      easing: "ease-out",
      fill: "backwards",
    });
    return () => {
      opening.cancel();
      fading.cancel();
    };
    // Opens once, when it first shows.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const close = (done: () => void) => {
    const element = ref.current;
    const content = element?.firstElementChild;
    if (closing.current) return;
    if (!element || !content || reducedMotion()) {
      done();
      return;
    }
    closing.current = true;
    for (const animation of element.getAnimations({ subtree: true })) animation.finish();
    content.animate([{ opacity: 1 }, { opacity: 0 }], {
      duration: FADE_MS,
      easing: "ease-in",
      fill: "forwards",
    });
    const collapsing = element.animate(
      [{ height: `${String(element.offsetHeight)}px` }, { height: "0px" }],
      {
        duration: OPEN_MS,
        delay: FADE_MS - 40,
        easing: "cubic-bezier(.4,0,.2,1)",
        fill: "forwards",
      },
    );
    void collapsing.finished.then(done, done);
  };
  const restore = () => {
    closing.current = false;
    for (const animation of ref.current?.getAnimations({ subtree: true }) ?? []) animation.cancel();
  };
  return { ref, close, restore };
}

/**
 * A new comment under a line. ⌘↩ posts it; Esc cancels. Once posted it
 * stays until its thread arrives (`onPosted`), so the two swap in place.
 */
export function CommentComposer({
  draft,
  onChange,
  onClose,
  onPosted,
}: {
  draft: CommentDraft;
  onChange: (body: string) => void;
  onClose: () => void;
  onPosted: (id: ReviewCommentId) => void;
}) {
  const streamId = useContext(Stream);
  const { run, busy, error } = useCommentAction();
  const { body } = draft;
  const { ref: revealRef, close } = useReveal(true);
  const cancel = () => {
    close(onClose);
  };
  if (streamId === null) return null;
  return (
    <div ref={revealRef} className="ct-reveal">
      <form
        className="cthread compose"
        onSubmit={(event) => {
          event.preventDefault();
          if (busy || body.trim() === "") return;
          run(
            { type: "add_review_comment", streamId, ...draft, body },
            {
              done: (outcome) => {
                if (outcome.type !== "review_comments_changed") return;
                replacing.add(outcome.commentId);
                onPosted(outcome.commentId);
              },
            },
          );
        }}
      >
        <div className="ct-msg">
          <Avatar author={{ type: "person" }} />
          <div className="ct-main">
            <TextArea
              className="ct-ta"
              rows={3}
              autoFocus
              placeholder="Leave a comment… (⌘↩ to post)"
              label="New comment"
              value={body}
              onChange={onChange}
              onKeyDown={(event) => {
                if (event.key === "Escape") cancel();
              }}
            />
          </div>
        </div>
        {error && <ErrorNotice error={apiErrorOf(error)} />}
        <div className="ct-foot">
          <span style={{ flex: 1 }} />
          <Button size="compact" variant="ghost" onClick={cancel}>
            Cancel
          </Button>
          <Button
            loading={busy}
            size="compact"
            type="submit"
            className="button-primary"
            disabled={busy || body.trim() === ""}
          >
            {busy ? "Saving…" : "Comment"}
          </Button>
        </div>
      </form>
    </div>
  );
}

function Avatar({ author }: { author: CommentAuthor }) {
  const agents = useContext(CommentAgents);
  if (author.type === "github") {
    return (
      <span className="ct-av github" aria-hidden="true">
        {author.login
          .replace(/\[bot\]$/, "")
          .slice(0, 2)
          .toUpperCase()}
      </span>
    );
  }
  const provider = author.type === "agent" ? agents.get(author.sessionId) : undefined;
  return (
    <span className={author.type === "person" ? "ct-av" : "ct-av agent"} aria-hidden="true">
      {author.type === "person"
        ? "You"
        : provider === undefined
          ? "AI"
          : SESSION_PROVIDERS[provider].initials}
    </span>
  );
}

interface MessageProps {
  severity?: CommentSeverity | null;
  author: CommentAuthor;
  body: string;
  edited: boolean;
  /** A reply, not the comment that opens the thread. */
  reply?: boolean;
  /** Link to the GitHub review thread/comment, when present. */
  githubUrl?: string | null;
  /** Local reply on a GitHub-linked thread that hasn't been published yet. */
  pendingSync?: boolean;
  /** Already synced to GitHub, so local edit/delete is disabled. */
  syncedToGithub?: boolean;
  draft: string | undefined;
  onDraft: (body: string) => void;
  deleting: boolean;
  onEdit: (body: string) => void;
  onDelete: () => void;
  onSave: (body: string) => void;
  onCancel: () => void;
  onConfirmDelete: () => void;
  busy: boolean;
}

/** One message in a thread: the comment or a reply, with Edit and Delete for your own. */
function Message({
  severity,
  author,
  body,
  edited,
  reply = false,
  githubUrl = null,
  pendingSync = false,
  syncedToGithub = false,
  draft,
  onDraft,
  deleting,
  onEdit,
  onDelete,
  onSave,
  onCancel,
  onConfirmDelete,
  busy,
}: MessageProps) {
  const editing = draft !== undefined;
  const authorName = useAuthorName();
  const openSession = useContext(OpenCommentSession);
  const mine = author.type === "person" && !syncedToGithub;
  return (
    <div className={`ct-msg${mine ? " mine" : ""}${reply ? " ct-reply" : ""}`}>
      <Avatar author={author} />
      <div className="ct-main">
        <div className="ct-meta">
          <b>{authorName(author)}</b>
          {author.type === "github" && author.isBot && <span className="ct-bot">Bot</span>}
          {severity && (
            <span className={`ct-sev ct-sev-${severity}`}>{COMMENT_SEVERITY[severity]}</span>
          )}
          {pendingSync && <span className="ct-gh-pending">Not posted to GitHub</span>}
          {githubUrl !== null && (
            <button
              type="button"
              className="ct-tool"
              onClick={() => void backend.openUrl(githubUrl)}
            >
              View on GitHub
            </button>
          )}
          {author.type === "agent" && openSession && (
            <button
              type="button"
              className="ct-tool"
              title="Open the session"
              onClick={() => {
                openSession(author.sessionId);
              }}
            >
              {severity ? "Agent review" : "Open session"}
            </button>
          )}
          {edited && <span className="ct-edited">edited</span>}
          {mine && !editing && !deleting && (
            <span className="ct-tools">
              <button
                type="button"
                className="ct-tool"
                onClick={() => {
                  onEdit(body);
                }}
              >
                Edit
              </button>
              <button type="button" className="ct-tool ct-tool-delete" onClick={onDelete}>
                Delete
              </button>
            </span>
          )}
        </div>
        {editing ? (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (!busy && draft.trim() !== "") onSave(draft);
            }}
          >
            <TextArea
              className="ct-ta"
              rows={2}
              autoFocus
              label="Edit comment"
              value={draft}
              onChange={onDraft}
              onKeyDown={(event) => {
                if (event.key === "Escape") onCancel();
              }}
            />
            <div className="ct-editbar">
              <span>⌘↩ to save · Esc to cancel</span>
              <span style={{ flex: 1 }} />
              <Button size="compact" variant="ghost" onClick={onCancel}>
                Cancel
              </Button>
              <Button
                loading={busy}
                size="compact"
                type="submit"
                disabled={busy || draft.trim() === ""}
              >
                Save
              </Button>
            </div>
          </form>
        ) : (
          <div className="ct-body">
            <GitHubProse body={body} images={author.type === "github"} />
          </div>
        )}
        {deleting && (
          <div className="ct-editbar ct-delbar">
            <span>{reply ? "Delete this reply?" : "Delete this comment and its replies?"}</span>
            <span style={{ flex: 1 }} />
            <Button size="compact" variant="ghost" onClick={onCancel}>
              Cancel
            </Button>
            <Button
              loading={busy}
              size="compact"
              className="ct-danger"
              disabled={busy}
              onClick={onConfirmDelete}
            >
              Delete
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

/** A reply that opens in when it arrives and closes up when deleted. */
function Reply({
  reply,
  message,
}: {
  reply: CodeReply;
  message: (
    replyId: ReviewReplyId,
    close: (then: () => void) => void,
    restore: () => void,
  ) => Omit<MessageProps, "author" | "body" | "edited">;
}) {
  const { ref, close, restore } = useReveal(arriving(reply.id, reply.createdAt));
  return (
    <div ref={ref} className="ct-reveal">
      <Message
        reply
        author={reply.author}
        body={reply.body}
        edited={reply.edited}
        githubUrl={reply.githubUrl}
        pendingSync={reply.pendingSync}
        syncedToGithub={reply.githubCommentId !== null}
        {...message(reply.id, close, restore)}
      />
    </div>
  );
}

function githubSyncLabel(comment: CodeComment): string | null {
  const github = comment.github;
  if (!github?.pendingSync) return null;
  const unsyncedReplies = comment.replies.filter((r) => r.pendingSync).length;
  if (github.pendingStatus !== null) {
    if (github.pendingStatus === "reopen") {
      return unsyncedReplies > 0 ? "Post & reopen on GitHub" : "Reopen on GitHub";
    }
    return unsyncedReplies > 0 ? "Post & resolve on GitHub" : "Resolve on GitHub";
  }
  return unsyncedReplies === 1 ? "Post reply to GitHub" : "Post replies to GitHub";
}

/**
 * A comment and its replies, under the line it's on. Open threads take a
 * reply or a resolution; resolved and won't-fix ones fold to a line unless
 * they still have changes pending sync to GitHub.
 */
export function CommentThread({ comment }: { comment: CodeComment }) {
  const streamId = useContext(Stream);
  const { run, busy, replying, syncing, error } = useCommentAction();
  const {
    ref: revealRef,
    close: closeThread,
    restore: restoreThread,
  } = useReveal(arriving(comment.id, comment.createdAt));
  const drafts = useContext(ThreadDrafts);
  const [draft, setDraft] = useState<ThreadDraft>(
    () => drafts?.get(comment.id) ?? { reply: "", edit: null },
  );
  // Saves finish after the person may have typed elsewhere in the thread, so
  // each change applies to the latest draft rather than the one it started from.
  const changeDraft = (change: Partial<ThreadDraft>) => {
    setDraft((current) => {
      const next = { ...current, ...change };
      drafts?.set(comment.id, next);
      return next;
    });
  };
  // Which message is being deleted: the comment (null) or a reply.
  const [deleting, setDeleting] = useState<ReviewReplyId | null | undefined>(undefined);
  const { reply } = draft;
  const [unfolded, setUnfolded] = useState(false);
  const openFixSession = useContext(OpenCommentSession);
  const agents = useContext(CommentAgents);
  const fixingBy = comment.fixingBy;
  const fixingProvider = fixingBy === null ? undefined : agents.get(fixingBy);
  const github = comment.github;
  const pendingSync = github?.pendingSync ?? false;
  const syncLabel = githubSyncLabel(comment);
  const needsWontFixNote = github?.pendingStatus === "needs_wont_fix_note";
  const done = comment.status !== "open";
  useSettle(revealRef, done);
  const settle = () => {
    changeDraft({ edit: null });
    setDeleting(undefined);
  };
  const applyStatus = (next: CodeComment["status"]) => {
    const setNextStatus = () => {
      run(
        { type: "set_review_comment_status", commentId: comment.id, status: next },
        {
          done: () => {
            setUnfolded(false);
          },
        },
      );
    };
    if (next !== "open" && reply.trim() !== "") {
      run(
        { type: "reply_to_review_comment", commentId: comment.id, body: reply },
        {
          done: () => {
            changeDraft({ reply: "" });
            setNextStatus();
          },
        },
      );
      return;
    }
    setNextStatus();
  };
  const syncToGithub = () => {
    if (streamId === null) return;
    run({
      type: "sync_review_comments_to_github",
      streamId,
      commentIds: [comment.id],
    });
  };
  const resolvedByLabel =
    comment.resolvedBy === null
      ? ""
      : comment.resolvedBy.type === "person"
        ? " by you"
        : comment.resolvedBy.type === "github"
          ? ` by @${comment.resolvedBy.login}`
          : " by the agent";
  const outcome = comment.status === "resolved" ? `✓ Resolved${resolvedByLabel}` : "Won’t fix";
  const message = (
    replyId: ReviewReplyId | null,
    close: (then: () => void) => void,
    restore: () => void,
  ) => ({
    draft: draft.edit?.replyId === replyId ? draft.edit.body : undefined,
    onDraft: (body: string) => {
      changeDraft({ edit: { replyId, body } });
    },
    deleting: deleting === replyId,
    busy,
    onEdit: (body: string) => {
      setDeleting(undefined);
      changeDraft({ edit: { replyId, body } });
    },
    onDelete: () => {
      changeDraft({ edit: null });
      setDeleting(replyId);
    },
    onCancel: settle,
    onSave: (body: string) => {
      run({ type: "edit_review_comment", commentId: comment.id, replyId, body }, { done: settle });
    },
    // It closes up first, then goes; if deleting fails it comes back.
    onConfirmDelete: () => {
      close(() => {
        run({ type: "delete_review_comment", commentId: comment.id, replyId }, { failed: restore });
      });
    },
  });
  return (
    <div ref={revealRef} className="ct-reveal" tabIndex={-1} data-comment-id={comment.id}>
      {done && !unfolded && draft.edit === null && !pendingSync ? (
        <div className="cthread resolved">
          <button
            type="button"
            className="ct-collapsed"
            onClick={() => {
              setUnfolded(true);
            }}
          >
            <span className={comment.status === "resolved" ? "ct-ok" : ""}>{outcome}</span>
            {comment.severity && (
              <span className={`ct-sev ct-sev-${comment.severity}`}>
                {COMMENT_SEVERITY[comment.severity]}
              </span>
            )}
            <span className="ct-sum">
              {plainText(githubMarkdown(comment.body)).replace(/\s+/g, " ").trim()}
            </span>
            {comment.replies.length > 0 && (
              <span>
                {comment.replies.length} {comment.replies.length === 1 ? "reply" : "replies"}
              </span>
            )}
          </button>
        </div>
      ) : (
        <div className={done ? "cthread resolved" : "cthread"}>
          {comment.anchor === null && (
            <div className="ct-outdated">
              <span className="ct-outdated-chip">Outdated</span>
              <code>{comment.lineText.trim() || "(blank line)"}</code>
              <span>line {comment.line}</span>
            </div>
          )}
          {fixingBy !== null && (
            <div className="ct-outdated">
              <button
                type="button"
                className="ct-tool"
                onClick={() => {
                  openFixSession?.(fixingBy);
                }}
              >
                Fixing ·{" "}
                {fixingProvider === undefined ? "Agent" : SESSION_PROVIDERS[fixingProvider].name} ·
                Open session
              </button>
            </div>
          )}
          <Message
            author={comment.author}
            severity={comment.severity}
            body={comment.body}
            edited={comment.edited}
            githubUrl={github?.url ?? null}
            syncedToGithub={github !== null && comment.author.type === "github"}
            {...message(null, closeThread, restoreThread)}
          />
          {comment.replies.map((r) => (
            <Reply key={r.id} reply={r} message={message} />
          ))}
          {error && <ErrorNotice error={apiErrorOf(error)} />}
          {done ? (
            <>
              {needsWontFixNote && (
                <form
                  className="ct-foot"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (busy || reply.trim() === "") return;
                    run(
                      { type: "reply_to_review_comment", commentId: comment.id, body: reply },
                      {
                        done: () => {
                          changeDraft({ reply: "" });
                        },
                      },
                    );
                  }}
                >
                  <TextInput
                    size="standard"
                    fill={false}
                    className="flex-1"
                    placeholder="Explain why you won’t fix this before syncing to GitHub…"
                    // Saving clears the box; typing meanwhile would be lost.
                    disabled={replying}
                    label="Won’t fix explanation"
                    value={reply}
                    onChange={(value) => {
                      changeDraft({ reply: value });
                    }}
                  />
                  <Button
                    loading={replying}
                    size="standard"
                    type="submit"
                    disabled={busy || reply.trim() === ""}
                  >
                    {replying ? "Saving…" : "Save note"}
                  </Button>
                </form>
              )}
              <div className="ct-foot">
                <span className={comment.status === "resolved" ? "ct-status ct-ok" : "ct-status"}>
                  {outcome}
                </span>
                {pendingSync && <span className="ct-gh-pending">Not posted to GitHub</span>}
                <span style={{ flex: 1 }} />
                {syncLabel !== null && streamId !== null && (
                  <Button
                    size="compact"
                    variant="solid"
                    loading={syncing}
                    disabled={busy || needsWontFixNote}
                    {...(needsWontFixNote
                      ? { title: "Add an explanatory comment before syncing to GitHub" }
                      : {})}
                    onClick={syncToGithub}
                  >
                    {syncing ? "Syncing…" : syncLabel}
                  </Button>
                )}
                <Button
                  size="compact"
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    applyStatus("open");
                  }}
                >
                  Reopen
                </Button>
                {!pendingSync && (
                  <Button
                    size="compact"
                    variant="ghost"
                    onClick={() => {
                      setUnfolded(false);
                    }}
                  >
                    Collapse
                  </Button>
                )}
              </div>
            </>
          ) : (
            <form
              className="ct-foot"
              onSubmit={(event) => {
                event.preventDefault();
                if (busy || reply.trim() === "") return;
                run(
                  { type: "reply_to_review_comment", commentId: comment.id, body: reply },
                  {
                    done: () => {
                      changeDraft({ reply: "" });
                    },
                  },
                );
              }}
            >
              <TextInput
                size="standard"
                fill={false}
                className="flex-1"
                placeholder="Reply…"
                // Saving clears the box; typing meanwhile would be lost.
                disabled={replying}
                label="Reply to comment"
                value={reply}
                onChange={(value) => {
                  changeDraft({ reply: value });
                }}
              />
              <Button
                loading={replying}
                size="standard"
                type="submit"
                disabled={busy || reply.trim() === ""}
              >
                {replying ? "Saving…" : "Reply"}
              </Button>
              {syncLabel !== null && streamId !== null && (
                <Button
                  loading={syncing}
                  size="standard"
                  variant="solid"
                  disabled={busy}
                  onClick={syncToGithub}
                >
                  {syncing ? "Syncing…" : syncLabel}
                </Button>
              )}
              <Button
                size="standard"
                variant="ghost"
                disabled={busy}
                onClick={() => {
                  applyStatus("resolved");
                }}
              >
                Resolve
              </Button>
              <Button
                size="standard"
                variant="ghost"
                disabled={busy}
                onClick={() => {
                  applyStatus("wont_fix");
                }}
              >
                Won’t fix
              </Button>
            </form>
          )}
        </div>
      )}
    </div>
  );
}
