import type { CommentState } from "../bindings/CommentState";
import type { StreamId } from "../bindings/StreamId";
import type { Action } from "../bindings/Action";
import type { Snooze } from "../bindings/Snooze";
import type { SnoozeStatus } from "../bindings/SnoozeStatus";
import type { StreamStatus } from "../bindings/StreamStatus";
import type { StreamSummary } from "../bindings/StreamSummary";

/** Browser/optimistic approximation until the core supplies inInbox. */
export function previewInInbox(
  status: Pick<StreamStatus, "involvement" | "snooze" | "lifecycle">,
): boolean {
  return (
    status.involvement === "yours" &&
    status.snooze.effective === null &&
    status.lifecycle.state === "open"
  );
}

const DAY = 24 * 60 * 60 * 1000;
const AWAKE: SnoozeStatus = { effective: null, own: null, inherited: [] };

type AttentionAction = Extract<Action, { type: "set_attention" }>;

/** Like the core: without a scope, a stream with a PR snoozes alone and any other its branch. */
function snoozesBranch(summary: StreamSummary | undefined, action: AttentionAction): boolean {
  if (action.change.state !== "snoozed") return false;
  if (action.change.scope !== null) return action.change.scope === "branch";
  const delivery = summary?.status.delivery ?? null;
  return delivery === null || delivery === "local_work";
}

function wakesAt(snooze: Snooze): number {
  return snooze.wake.kind === "time" ? snooze.wake.at : snooze.wake.fallbackAt;
}

/** Whichever snooze wakes last holds the stream, as in the core. */
function withEffective(own: Snooze | null, inherited: Snooze[]): SnoozeStatus {
  const effective = [...(own === null ? [] : [own]), ...inherited].reduce<Snooze | null>(
    (latest, snooze) => (latest !== null && wakesAt(latest) >= wakesAt(snooze) ? latest : snooze),
    null,
  );
  return { effective, own, inherited };
}

/** The snooze a set_attention action gives its own stream, approximated until the core answers. */
function ownSnooze(summary: StreamSummary, action: AttentionAction, now: number): Snooze | null {
  if (action.change.state !== "snoozed") return null;
  return {
    source: { id: summary.stream.id, title: summary.stream.title },
    scope: snoozesBranch(summary, action) ? "branch" : "stream",
    snoozedAt: now,
    wake:
      action.change.until === null
        ? { kind: "activity", fallbackAt: now + 7 * DAY }
        : { kind: "time", at: action.change.until },
  };
}

/** Presentation only. The core remains authoritative for readiness and persisted state. */
export function optimisticSummary(
  summary: StreamSummary,
  actions: readonly Action[],
): StreamSummary {
  return actions.reduce((current, action) => {
    if (action.type === "set_attention") {
      if (action.streamId !== current.stream.id) return current;
      const attention = action.change.state === "cancelled" ? "done" : action.change.state;
      const own = ownSnooze(current, action, Date.now());
      const lifecycle = {
        ...current.status.lifecycle,
        state: attention === "done" ? ("done" as const) : ("open" as const),
      };
      const snooze = own === null ? AWAKE : withEffective(own, current.status.snooze.inherited);
      return {
        ...current,
        effectiveAttention: attention,
        status: {
          ...current.status,
          lifecycle,
          snooze,
          inInbox: previewInInbox({ ...current.status, lifecycle, snooze }),
        },
        stream: {
          ...current.stream,
          attention,
          snoozedUntil: action.change.state === "snoozed" ? action.change.until : null,
          snoozeScope: action.change.state === "snoozed" ? action.change.scope : null,
        },
      };
    }
    if (action.type === "edit_stream") {
      return action.streamId === current.stream.id
        ? {
            ...current,
            stream: {
              ...current.stream,
              title: action.title ?? current.stream.title,
              intent: action.intent ?? current.stream.intent,
            },
          }
        : current;
    }
    if (action.type === "edit_context") {
      return action.streamId === current.stream.id
        ? { ...current, stream: { ...current.stream, intent: action.markdown.trim() } }
        : current;
    }
    if (action.type === "set_note") {
      return action.streamId === current.stream.id
        ? {
            ...current,
            stream: {
              ...current.stream,
              note:
                action.text.trim() === ""
                  ? null
                  : { text: action.text.trim(), writtenAt: Date.now() },
            },
          }
        : current;
    }
    if (action.type === "set_stream_kind") {
      return action.streamId === current.stream.id
        ? { ...current, stream: { ...current.stream, kind: action.kind } }
        : current;
    }
    if (action.type === "set_stream_pinned") {
      return action.streamId === current.stream.id
        ? {
            ...current,
            stream: {
              ...current.stream,
              pinnedAt: action.pinned ? (current.stream.pinnedAt ?? Date.now()) : null,
            },
          }
        : current;
    }
    if (action.type === "set_parent") {
      return action.streamIds.includes(current.stream.id)
        ? { ...current, stream: { ...current.stream, parentId: action.parentId } }
        : current;
    }
    return current;
  }, summary);
}

// Separate from query data so an in-flight refetch cannot undo a pending edit.
const pending = new Map<symbol, Action>();
let snapshot: readonly Action[] = [];
const listeners = new Set<() => void>();
function publish() {
  snapshot = [...pending.values()];
  for (const listener of listeners) listener();
}

export const pendingActions = {
  snapshot: () => snapshot,
  subscribe: (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
  add: (action: Action) => {
    if (
      ![
        "set_attention",
        "edit_stream",
        "set_note",
        "set_stream_kind",
        "set_stream_pinned",
        "set_parent",
        "set_comment_state",
        "set_settings",
        "set_agent_preference",
        "end_session",
      ].includes(action.type)
    )
      return undefined;
    const token = Symbol();
    pending.set(token, action);
    publish();
    return token;
  },
  remove: (token: symbol) => {
    if (pending.delete(token)) publish();
  },
};

/** A comment nobody has viewed, snoozed, or finished. */
export function newCommentState(linkId: string, commentId: string): CommentState {
  return {
    linkId,
    commentId,
    viewedAt: null,
    snoozed: false,
    snoozedUntil: null,
    snoozedAt: null,
    doneAt: null,
  };
}

/** Applies a `set_comment_state` change in place, as the core does. */
export function applyCommentChange(
  state: CommentState,
  change: Extract<Action, { type: "set_comment_state" }>["change"],
  now: number,
): void {
  switch (change.state) {
    case "viewed":
      state.viewedAt ??= now;
      break;
    case "snoozed":
      state.snoozed = true;
      state.snoozedUntil = change.until;
      state.snoozedAt = now;
      break;
    case "active":
    case "done":
      state.snoozed = false;
      state.snoozedUntil = null;
      state.snoozedAt = null;
      state.doneAt = change.state === "done" ? now : null;
      break;
  }
}

export function optimisticComments(
  states: readonly CommentState[],
  streamId: StreamId,
  actions: readonly Action[],
): CommentState[] {
  let result = [...states];
  for (const action of actions) {
    if (action.type !== "set_comment_state" || action.streamId !== streamId) continue;
    const previous = result.find(
      (state) => state.linkId === action.linkId && state.commentId === action.commentId,
    );
    const state =
      previous === undefined ? newCommentState(action.linkId, action.commentId) : { ...previous };
    applyCommentChange(state, action.change, Date.now());
    result = result.filter(
      (entry) => entry.linkId !== action.linkId || entry.commentId !== action.commentId,
    );
    result.push(state);
  }
  return result;
}

/**
 * Snoozing a branch defers its unfinished descendants without changing their
 * own snoozes; waking a stream frees what inherited its snooze. Done changes
 * only the named stream.
 */
export function optimisticStreams(
  streams: readonly StreamSummary[],
  actions: readonly Action[],
): StreamSummary[] {
  let result = [...streams];
  for (const action of actions) {
    if (action.type !== "set_attention" || action.change.state === "done") {
      result = result.map((summary) => optimisticSummary(summary, [action]));
      continue;
    }
    const target = result.find((summary) => summary.stream.id === action.streamId);
    if (action.change.state === "active" || action.change.state === "cancelled") {
      const source = action.streamId;
      result = result.map((summary) => {
        if (summary.stream.id === source) return optimisticSummary(summary, [action]);
        const { own, inherited } = summary.status.snooze;
        if (!inherited.some((snooze) => snooze.source.id === source)) return summary;
        const snooze = withEffective(
          own,
          inherited.filter((s) => s.source.id !== source),
        );
        return {
          ...summary,
          effectiveAttention: snooze.effective === null ? "active" : "snoozed",
          status: {
            ...summary.status,
            snooze,
            inInbox: previewInInbox({ ...summary.status, snooze }),
          },
        };
      });
      continue;
    }
    const below = new Set<string>();
    if (snoozesBranch(target, action)) {
      const parents = new Set([action.streamId]);
      for (const id of parents) {
        for (const summary of result) {
          if (summary.stream.parentId === id && !parents.has(summary.stream.id)) {
            parents.add(summary.stream.id);
            below.add(summary.stream.id);
          }
        }
      }
    }
    const branchSnooze = target === undefined ? null : ownSnooze(target, action, Date.now());
    result = result.map((summary) =>
      summary.stream.id === action.streamId
        ? optimisticSummary(summary, [action])
        : below.has(summary.stream.id) &&
            summary.stream.attention !== "done" &&
            branchSnooze !== null
          ? {
              ...summary,
              effectiveAttention: "snoozed",
              status: {
                ...summary.status,
                inInbox: false,
                snooze: withEffective(summary.status.snooze.own, [
                  branchSnooze,
                  ...summary.status.snooze.inherited.filter(
                    (s) => s.source.id !== branchSnooze.source.id,
                  ),
                ]),
              },
            }
          : summary,
    );
  }
  return result;
}
