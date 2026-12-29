import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import { closestDialog } from "../lib/keyboardTargets";
import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import type { StreamCode } from "../bindings/StreamCode";
import { ReviewCard, showsReviewCard } from "./ReviewCard";
import { useQueryClient } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  memo,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ComponentProps,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
  type SetStateAction,
} from "react";
import { pendingMessages, promptText, turnOf, unconfirmed } from "../lib/pendingMessages";
import { bottomOf, createChatMotion, takesFocus, type ChatMotion } from "../lib/chatMotion";
import { arrived, isArriving } from "../lib/sessionLaunch";

import { apiErrorOf, backend } from "../api";
import {
  useSessionDevice,
  useSessionSuggestion,
  queryKeys,
  requestStateRefresh,
  useDispatch,
  useSessionDetail,
} from "../api/queries";
import type { Approval } from "../bindings/Approval";
import type { AgentTask } from "../bindings/AgentTask";
import type { ApprovalDecision } from "../bindings/ApprovalDecision";
import type { ItemStatus } from "../bindings/ItemStatus";
import type { StreamId } from "../bindings/StreamId";
import type { Session } from "../bindings/Session";
import type { SessionId } from "../bindings/SessionId";
import type { SessionItem } from "../bindings/SessionItem";
import type { SessionItemRecord } from "../bindings/SessionItemRecord";
import type { SessionSuggestion } from "../bindings/SessionSuggestion";
import type { SessionTurn } from "../bindings/SessionTurn";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { SessionState } from "../bindings/SessionState";
import { plainText } from "../lib/markdown";
import { isWakeMessage, watchedTargets } from "../lib/eventWatch";
import { absoluteDate, relativeTime, shortDate, startsNewSitting } from "../lib/format";
import { readStored, writeStored } from "../lib/storage";
import { useToday } from "../lib/useToday";
import {
  anyFailed,
  changeTotals,
  describeActivity,
  filesLabel,
  formatDuration,
  splitPath,
  describeTool,
  describeToolInProgress,
  type ChangeTotals,
} from "../lib/transcript";
import { Button } from "./Button";
import { ChatReply } from "./ChatReply";
import { Checkbox } from "./Checkbox";
import { Disclosure } from "./Disclosure";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import type { SessionChoice } from "./useSessionDraft";
import { defaultApproval, rememberApproval } from "../lib/approvalPreference";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { ImageSession, MarkdownImage, Prose } from "./Prose";
import { Select, type SelectOption } from "./Select";
import { SessionFailureNotice } from "./SessionFailureNotice";
import { SessionComposer } from "./SessionComposer";
import { SessionFiles } from "./SessionFiles";
import { useCopy } from "./useCopy";
import { moveSessionDraft, readSessionDraft, useSessionDraft } from "./useSessionDraft";
import { ChevronIcon, CopyIcon } from "./Icons";
import { windowOf } from "../lib/realms";

const SESSION_STATE_LABEL: Record<SessionState, string> = {
  starting: "Starting",
  working: "Working",
  waiting_for_approval: "Needs approval",
  waiting_for_input: "Needs input",
  idle: "Turn finished",
  interrupted: "Interrupted",
  failed: "Failed",
};

const ACTIVE: readonly SessionState[] = [
  "starting",
  "working",
  "waiting_for_approval",
  "waiting_for_input",
];
export const isActive = (state: SessionState) => ACTIVE.includes(state);

interface Live {
  /** Agent text being written, by item id. */
  streaming: ReadonlyMap<string, string>;
  /** Items started but not finished (a running command), by item id. */
  running: ReadonlyMap<string, SessionItem>;
}

const EMPTY_LIVE: Live = { streaming: new Map(), running: new Map() };
const EMPTY_RECORDS: SessionItemRecord[] = [];
const EMPTY_QUESTIONS: Approval[] = [];

function readPosition(key: string) {
  const stored = readStored(key);
  if (!stored) return null;
  try {
    const position: unknown = JSON.parse(stored);
    if (
      Array.isArray(position) &&
      typeof position[0] === "string" &&
      typeof position[1] === "number" &&
      Number.isFinite(position[1])
    ) {
      return { turnId: position[0], offset: position[1] };
    }
  } catch {
    // An invalid position starts at the latest output.
  }
  return null;
}

interface LiveStore {
  subscribe: (listener: () => void) => () => void;
  snapshot: () => Live;
  update: (transform: (current: Live) => Live) => void;
  reset: () => void;
}

function createLiveStore(): LiveStore {
  let current: Live = EMPTY_LIVE;
  const listeners = new Set<() => void>();
  return {
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    snapshot: () => current,
    update: (transform) => {
      const next = transform(current);
      if (next === current) return;
      current = next;
      for (const listener of listeners) listener();
    },
    reset: () => {
      if (current === EMPTY_LIVE) return;
      current = EMPTY_LIVE;
      for (const listener of listeners) listener();
    },
  };
}

/** No-op store for settled turns so their component type never changes on settlement. */
const EMPTY_LIVE_STORE: LiveStore = {
  subscribe: () => () => undefined,
  snapshot: () => EMPTY_LIVE,
  update: () => undefined,
  reset: () => undefined,
};

function useLiveTranscriptStore(sessionId: string): LiveStore {
  const client = useQueryClient();
  const deviceId = useSessionDevice(sessionId);
  const clearPendingRef = useRef<() => void>(() => undefined);
  // One store per sessionId so streaming updates only re-render subscribed turns.
  const store = useMemo(() => {
    const base = createLiveStore();
    return {
      ...base,
      reset: () => {
        clearPendingRef.current();
        base.reset();
      },
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  useEffect(() => {
    let disposed = false;
    let token: number | null = null;
    let frame: number | null = null;
    const pendingDeltas = new Map<string, string>();
    const cancelFlush = () => {
      if (frame !== null) {
        cancelAnimationFrame(frame);
        frame = null;
      }
    };
    clearPendingRef.current = () => {
      cancelFlush();
      pendingDeltas.clear();
    };
    const flushDeltas = () => {
      cancelFlush();
      if (pendingDeltas.size === 0) return;
      const batch = [...pendingDeltas.entries()];
      pendingDeltas.clear();
      store.update((current) => {
        const streaming = new Map(current.streaming);
        for (const [itemId, delta] of batch) {
          streaming.set(itemId, (streaming.get(itemId) ?? "") + delta);
        }
        return { ...current, streaming };
      });
    };
    const scheduleFlush = () => {
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        flushDeltas();
      });
    };
    const without = <T,>(map: ReadonlyMap<string, T>, key: string) => {
      if (!map.has(key)) return map;
      const next = new Map(map);
      next.delete(key);
      return next;
    };
    const key = queryKeys.session(sessionId, deviceId);
    const onEvent = (event: import("../bindings/SessionEvent").SessionEvent) => {
      if (disposed) return;
      switch (event.type) {
        case "snapshot":
          cancelFlush();
          pendingDeltas.clear();
          // Sent again after a lost connection, so what was running may have finished.
          store.update(() => ({
            streaming: new Map(event.streaming.map((entry) => [entry.itemId, entry.text])),
            running: new Map(),
          }));
          break;
        case "item_started":
          if (event.item.type === "agent_message") {
            store.update((current) =>
              current.streaming.has(event.itemId)
                ? current
                : { ...current, streaming: new Map(current.streaming).set(event.itemId, "") },
            );
          } else {
            store.update((current) => ({
              ...current,
              running: new Map(current.running).set(event.itemId, event.item),
            }));
          }
          break;
        case "agent_delta":
          pendingDeltas.set(event.itemId, (pendingDeltas.get(event.itemId) ?? "") + event.delta);
          scheduleFlush();
          break;
        case "item_completed":
          pendingDeltas.delete(event.record.itemId);
          if (pendingDeltas.size === 0) cancelFlush();
          client.setQueryData<{ items: SessionItemRecord[] }>(
            key,
            (old) =>
              old && !old.items.some((record) => record.itemId === event.record.itemId)
                ? { ...old, items: [...old.items, event.record] }
                : old,
            // The rest of the detail is as old as its last fetch.
            { updatedAt: client.getQueryState(key)?.dataUpdatedAt ?? 0 },
          );
          // Views hear about the record in a later task. Until then its live
          // text stays, so the message never blinks out.
          setTimeout(() => {
            store.update((current) => {
              const streaming = without(current.streaming, event.record.itemId);
              const running = without(current.running, event.record.itemId);
              return streaming === current.streaming && running === current.running
                ? current
                : { streaming, running };
            });
          }, 0);
          break;
        case "speech":
          // Said aloud by Dingus's voice; never shown in the chat.
          break;
        case "changed":
          // Session state also drives the sidebar and the stream's next step.
          requestStateRefresh(client);
          break;
      }
    };
    void (
      deviceId === undefined
        ? backend.attachSession(sessionId, onEvent)
        : backend.attachSession(sessionId, onEvent, deviceId)
    )
      .then((attached) => {
        token = attached;
        if (disposed) {
          void (deviceId === undefined
            ? backend.detachSession(sessionId, attached)
            : backend.detachSession(sessionId, attached, deviceId));
        }
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      clearPendingRef.current = () => undefined;
      cancelFlush();
      pendingDeltas.clear();
      if (token !== null) {
        void (deviceId === undefined
          ? backend.detachSession(sessionId, token)
          : backend.detachSession(sessionId, token, deviceId));
      }
    };
  }, [sessionId, deviceId, client, store]);

  return store;
}

/**
 * Subscribes to a session's live updates from the core: text being
 * written, running items, and finished items added to its cached view.
 */
export function useLiveTranscript(sessionId: string): Live {
  const store = useLiveTranscriptStore(sessionId);
  return useSyncExternalStore(store.subscribe, store.snapshot, () => EMPTY_LIVE);
}

/**
 * Sizes an element to fill the rest of the main pane, so a session reads like a
 * window: its transcript scrolls inside and its composer stays on screen.
 */
export function useFillRemainingHeight(ref: RefObject<HTMLElement | null>, ready: boolean) {
  useLayoutEffect(() => {
    const element = ref.current;
    const main = element?.closest(".main");
    if (!element || !(main instanceof HTMLElement) || element.closest(".stream-sessions")) return;
    // Leave exactly the content area's bottom padding, so the pane itself never scrolls.
    const content = element.closest(".main-content");
    const bottomGap = content ? parseFloat(getComputedStyle(content).paddingBottom) : 0;
    const update = () => {
      const top =
        element.getBoundingClientRect().top - main.getBoundingClientRect().top + main.scrollTop;
      element.style.height = `${Math.max(420, main.clientHeight - top - bottomGap)}px`;
    };
    update();
    const observer = new (windowOf(main).ResizeObserver)(update);
    observer.observe(main);
    return () => {
      observer.disconnect();
    };
  }, [ref, ready]);
}

/** Calls back when a scroller or anything in it changes size, including parts added later. */
function watchSize(element: HTMLElement, onChange: () => void): () => void {
  const resizes = new (windowOf(element).ResizeObserver)(onChange);
  const watch = () => {
    resizes.disconnect();
    resizes.observe(element);
    for (const child of element.children) resizes.observe(child);
  };
  const mutations = new MutationObserver(() => {
    watch();
    onChange();
  });
  watch();
  mutations.observe(element, { childList: true });
  return () => {
    resizes.disconnect();
    mutations.disconnect();
  };
}

/** A scroll this soon after the reader's own wheel, touch, or key counts as theirs. */
const HAND_SCROLL_MS = 400;
/** How long "Latest" takes to slide to the bottom. */
const SLIDE_MS = 420;

/** One session: what the agent was told, what happened, what it needs, and a way to continue. */
export function SessionView({
  sessionId,
  sessions,
  targetTurn,
  reviewCode,
  onShowComment,
  onShowInCode,
  hideOptions = false,
  hideHint = false,
  configuredChoice,
  agentLabel,
  chat = false,
  liveWords = null,
  sendingWords = null,
  onNewSession,
}: {
  sessionId: SessionId;
  sessions: readonly Session[];
  reviewCode: StreamCode | null | undefined;
  onShowComment: (id: string) => void;
  /** Opens the stream's new session, for work this session can't do. */
  onNewSession?: (() => void) | undefined;
  targetTurn?: { turnId?: string } | undefined;
  /** Opens the stream's Code tab, at a file when given. */
  onShowInCode?: ((path?: string) => void) | undefined;
  /** Hide model, effort, and approval pickers (e.g. Oracle flyout configured in Settings). */
  hideOptions?: boolean;
  /** Hide the composer keyboard/command hint line at the bottom. */
  hideHint?: boolean;
  /** External model/effort/approval defaults (e.g. from Oracle settings) applied on the next turn. */
  configuredChoice?: SessionChoice | undefined;
  /** Override the agent name shown in composer placeholders (e.g. "Oracle"). */
  agentLabel?: string;
  /** Read like a messaging app: a bubble per message, typing dots, and motion between them. */
  chat?: boolean;
  /** What the person is saying to Dingus right now, shown as their bubble as they say it. */
  liveWords?: string | null;
  /** What they just said, on its way: shown as their message until the chat has it. */
  sendingWords?: string | null;
}) {
  return (
    <ImageSession value={sessionId}>
      <SessionContent
        sessionId={sessionId}
        sessions={sessions}
        targetTurn={targetTurn}
        reviewCode={reviewCode}
        onShowComment={onShowComment}
        onShowInCode={onShowInCode}
        hideOptions={hideOptions}
        hideHint={hideHint}
        configuredChoice={configuredChoice}
        agentLabel={agentLabel}
        chat={chat}
        liveWords={liveWords}
        sendingWords={sendingWords}
        onNewSession={onNewSession}
      />
    </ImageSession>
  );
}

function SessionContent({
  sessionId,
  sessions,
  targetTurn,
  reviewCode,
  onShowComment,
  onShowInCode,
  hideOptions,
  hideHint,
  configuredChoice,
  agentLabel,
  chat,
  liveWords,
  sendingWords,
  onNewSession,
}: {
  sessionId: SessionId;
  sessions: readonly Session[];
  reviewCode: StreamCode | null | undefined;
  onShowComment: (id: string) => void;
  onNewSession: (() => void) | undefined;
  targetTurn: { turnId?: string } | undefined;
  onShowInCode: ((path?: string) => void) | undefined;
  hideOptions: boolean;
  hideHint: boolean;
  configuredChoice: SessionChoice | undefined;
  agentLabel: string | undefined;
  chat: boolean;
  liveWords: string | null;
  sendingWords: string | null;
}) {
  const detail = useSessionDetail(sessionId);
  const [replyToSend, setReplyToSend] = useState<string | null>(null);
  const recipients = useMemo(
    () =>
      sessions
        .filter((session) => session.id !== sessionId && !isActive(session.state))
        .map((session) => ({
          value: session.id,
          label: `${plainText(session.title)} · ${SESSION_PROVIDERS[session.provider].name}${session.endedAt === null ? "" : " · Ended"}`,
        })),
    [sessions, sessionId],
  );
  const sendReply = recipients.length > 0 ? setReplyToSend : undefined;
  const reviewComments = useMemo(
    () =>
      reviewCode
        ? [...reviewCode.files.flatMap((file) => file.comments), ...reviewCode.unlistedComments]
        : [],
    [reviewCode],
  );
  const cardsByTurn = useMemo(() => {
    const cards = new Map<string, { attached: ReactNode[]; outcome: ReactNode[] }>();
    for (const review of reviewCode?.reviews ?? []) {
      if (
        review.sessionId !== sessionId ||
        review.turnId === null ||
        !showsReviewCard(review, reviewComments)
      )
        continue;
      const turn = cards.get(review.turnId) ?? { attached: [], outcome: [] };
      turn[review.kind === "address" ? "attached" : "outcome"].push(
        <ReviewCard
          key={review.id}
          review={review}
          comments={reviewComments}
          onShowComment={onShowComment}
        />,
      );
      cards.set(review.turnId, turn);
    }
    return cards;
  }, [reviewCode, reviewComments, sessionId, onShowComment]);
  const liveStore = useLiveTranscriptStore(sessionId);
  // A session just started from the middle of the panel fades its first output in.
  const [arriving] = useState(() => isArriving(sessionId));
  // A new chat hands its cursor over too, unless it has moved elsewhere since.
  const [autoFocus] = useState(() => chat && takesFocus(sessionId));
  useEffect(() => {
    arrived(sessionId);
  }, [sessionId]);
  const dispatch = useDispatch();
  const quietRead = useDispatch(undefined, { quiet: true });
  const markTurnReadMutate = quietRead.mutate;
  const markTurnRead = useCallback(
    (streamId: StreamId, turnId: string) => {
      markTurnReadMutate({
        type: "set_sources_read",
        streamId,
        sources: [{ type: "session_output", sessionId, turnId }],
        read: true,
      });
    },
    [markTurnReadMutate, sessionId],
  );
  const sentMessages = useSyncExternalStore(pendingMessages.subscribe, () =>
    pendingMessages.of(sessionId),
  );
  const sending = sentMessages.some((message) => message.acceptedAt === null);
  const { data: transcript, dataUpdatedAt: fetchedAt } = detail;
  const sessionActive = transcript !== undefined && isActive(transcript.summary.session.state);
  const prevLiveRef = useRef<{ store: LiveStore; active: boolean }>({
    store: liveStore,
    active: false,
  });
  useEffect(() => {
    const prev = prevLiveRef.current;
    if (prev.store === liveStore && prev.active && !sessionActive) {
      liveStore.reset();
    }
    prevLiveRef.current = { store: liveStore, active: sessionActive };
  }, [liveStore, sessionActive]);
  const waiting = useMemo(
    () =>
      transcript === undefined
        ? []
        : unconfirmed(sentMessages, {
            turns: transcript.turns,
            items: transcript.items,
            active: isActive(transcript.summary.session.state),
            currentTurnId: transcript.summary.session.currentTurnId,
            fetchedAt,
          }),
    [sentMessages, transcript, fetchedAt],
  );
  // Cleared together: a record that confirmed one steer must not confirm its twin.
  const allConfirmed = transcript !== undefined && !sending && waiting.length === 0;
  useEffect(() => {
    if (allConfirmed) pendingMessages.clear(sessionId);
  }, [allConfirmed, sentMessages, sessionId]);
  const lastTurn = detail.data?.turns.at(-1);
  const transcriptRef = useRef<{
    turns: readonly SessionTurn[];
    items: readonly SessionItemRecord[];
  }>({ turns: [], items: [] });
  useLayoutEffect(() => {
    transcriptRef.current = {
      turns: detail.data?.turns ?? [],
      items: detail.data?.items ?? [],
    };
  }, [detail.data?.turns, detail.data?.items]);
  const scroller = useRef<HTMLDivElement>(null);
  const lastTop = useRef(0);
  /** When the reader last scrolled by hand (wheel, touch, scrollbar, keys). Only that
   *  stops following: content shrinking moves the scroll too, and isn't the reader. */
  const scrolledByHand = useRef(Number.NEGATIVE_INFINITY);
  const byHand = () => {
    scrolledByHand.current = performance.now();
  };
  /** The pointer is down in the transcript: dragging the scrollbar, or selecting text. */
  const held = useRef(false);
  const hold = (event: ReactPointerEvent) => {
    held.current = true;
    const view = windowOf(event.currentTarget);
    // It can be let go anywhere.
    const release = () => {
      held.current = false;
      byHand();
      view.removeEventListener("pointerup", release, true);
      view.removeEventListener("pointercancel", release, true);
    };
    view.addEventListener("pointerup", release, true);
    view.addEventListener("pointercancel", release, true);
  };
  const windowRef = useRef<HTMLDivElement>(null);
  useFillRemainingHeight(windowRef, detail.isSuccess);
  const positionKey = `mergetray.sessionPosition.${sessionId}`;
  const [savedPosition] = useState(() => readPosition(positionKey));
  const restored = useRef(false);
  const positionTimer = useRef<number | undefined>(undefined);
  const [previousTarget, setPreviousTarget] = useState(targetTurn);
  // Follow new output only while the reader is at the bottom; scrolling up to
  // read stops following until they come back down.
  const [followOverride, setFollowing] = useState<boolean | null>(() =>
    targetTurn?.turnId === undefined ? null : false,
  );
  if (previousTarget !== targetTurn) {
    setPreviousTarget(targetTurn);
    if (targetTurn?.turnId !== undefined) setFollowing(false);
  }
  const following =
    followOverride ??
    (savedPosition === null ||
      !detail.data?.turns.some((turn) => turn.turnId === savedPosition.turnId));
  const visibleTurn = detail.data?.turns.at(-1)?.turnId;
  const visibleSession = detail.data?.summary;
  // Review cards change the transcript's layout when they first arrive.
  const transcriptReady = detail.isSuccess && reviewCode !== undefined;
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element || !transcriptReady) return;
    if (targetTurn?.turnId) {
      document.getElementById(`output-${targetTurn.turnId}`)?.scrollIntoView({ block: "end" });
    } else if (!restored.current && savedPosition !== null) {
      const turn = document.getElementById(`turn-${savedPosition.turnId}`);
      if (turn) {
        element.scrollTop +=
          turn.getBoundingClientRect().top -
          element.getBoundingClientRect().top +
          savedPosition.offset;
        lastTop.current = element.scrollTop;
      }
    }
    restored.current = true;
  }, [targetTurn, transcriptReady, savedPosition]);

  const savePosition = useCallback(
    (element: HTMLDivElement) => {
      if (positionTimer.current === undefined) return;
      window.clearTimeout(positionTimer.current);
      positionTimer.current = undefined;
      const top = element.getBoundingClientRect().top;
      let anchor;
      for (const turn of element.querySelectorAll(".conversation > li[id]")) {
        const rect = turn.getBoundingClientRect();
        anchor = [turn.id.slice("turn-".length), top - rect.top];
        if (rect.bottom > top) break;
      }
      if (anchor) writeStored(positionKey, JSON.stringify(anchor));
    },
    [positionKey],
  );
  useLayoutEffect(() => {
    const element = scroller.current;
    if (!element) return;
    const flush = () => {
      savePosition(element);
    };
    window.addEventListener("pagehide", flush);
    return () => {
      window.removeEventListener("pagehide", flush);
      flush();
    };
  }, [detail.isSuccess, savePosition]);

  const itemsByTurn = useMemo(() => {
    const turns = new Map<string, SessionItemRecord[]>();
    for (const record of detail.data?.items ?? []) {
      const records = turns.get(record.turnId);
      if (records) records.push(record);
      else turns.set(record.turnId, [record]);
    }
    return turns;
  }, [detail.data?.items]);
  // Sent messages the transcript lacks, under the turn each belongs to. A
  // follow-up's own turn can be reported before the message in it.
  const { waitingByTurn, starting } = useMemo(() => {
    const byTurn = new Map<string, SessionItemRecord[]>();
    const unplaced: SessionItemRecord[] = [];
    for (const message of waiting) {
      const turnId =
        transcript &&
        turnOf(message, {
          turns: transcript.turns,
          items: transcript.items,
          currentTurnId: transcript.summary.session.currentTurnId,
        });
      const record: SessionItemRecord = {
        itemId: message.id,
        turnId: turnId ?? message.id,
        item: { type: "user_message", text: message.text },
        completedAt: message.sentAt,
      };
      if (turnId === undefined) {
        unplaced.push(record);
      } else {
        byTurn.set(turnId, [...(byTurn.get(turnId) ?? itemsByTurn.get(turnId) ?? []), record]);
      }
    }
    const first = unplaced[0];
    const starting: { turn: SessionTurn; records: SessionItemRecord[] } | null = first
      ? {
          turn: {
            turnId: first.itemId,
            status: "in_progress",
            error: null,
            startedAt: first.completedAt,
            completedAt: null,
          },
          records: unplaced,
        }
      : null;
    return { waitingByTurn: byTurn, starting };
  }, [waiting, transcript, itemsByTurn]);
  const questionsByTurn = useMemo(() => {
    const turns = new Map<string, Approval[]>();
    for (const approval of detail.data?.approvals ?? []) {
      if (approval.kind !== "question") continue;
      const questions = turns.get(approval.turnId);
      if (questions) questions.push(approval);
      else turns.set(approval.turnId, [approval]);
    }
    return turns;
  }, [detail.data?.approvals]);
  const readTurnIds = useMemo(() => {
    const ids = new Set<string>();
    for (const source of detail.data?.readSources ?? []) {
      if (source.type === "session_output") ids.add(source.turnId);
    }
    return ids;
  }, [detail.data?.readSources]);
  const unreadTurnIds = useMemo(() => {
    const ids = new Set<string>();
    for (const source of detail.data?.unreadSources ?? []) {
      if (source.type === "session_output") ids.add(source.turnId);
    }
    return ids;
  }, [detail.data?.unreadSources]);

  const motion = useRef<ChatMotion | null>(null);
  const contentSize = (detail.data?.items.length ?? 0) + (detail.data?.approvals.length ?? 0);
  const pinToBottom = useCallback(() => {
    const element = scroller.current;
    if (element) {
      element.scrollTop = chat ? bottomOf(element) : element.scrollHeight;
      lastTop.current = element.scrollTop;
      motion.current?.update();
    }
  }, [chat]);
  useLayoutEffect(() => {
    const element = scroller.current;
    const view = windowRef.current;
    if (!chat || !element || !view) return;
    if (following) {
      element.scrollTop = bottomOf(element);
      lastTop.current = element.scrollTop;
    }
    const moving = createChatMotion(view, sessionId);
    motion.current = moving;
    const stop = watchSize(element, moving.update);
    return () => {
      stop();
      motion.current = null;
    };
  }, [chat, following, sessionId, detail.isSuccess]);
  useEffect(() => {
    if (following) pinToBottom();
  }, [
    contentSize,
    following,
    detail.isPending,
    visibleTurn,
    visibleSession?.session.state,
    pinToBottom,
  ]);

  // Watch new transcript children too, including cards that grow after loading.
  useEffect(() => {
    const element = scroller.current;
    if (!element || !following) return;
    const stop = watchSize(element, pinToBottom);
    pinToBottom();
    return stop;
  }, [following, detail.isSuccess, pinToBottom]);

  const followLatest = useCallback(() => {
    restored.current = true;
    window.clearTimeout(positionTimer.current);
    positionTimer.current = undefined;
    writeStored(positionKey, "");
    setFollowing(true);
  }, [positionKey]);

  // Talking to Dingus is adding to the conversation, like sending a message: back to the
  // bottom, following again, wherever the reader had scrolled.
  const talking = liveWords !== null && liveWords.trim() !== "";
  const wasTalking = useRef(false);
  useEffect(() => {
    if (talking && !wasTalking.current) {
      followLatest();
      pinToBottom();
    }
    wasTalking.current = talking;
  }, [talking, followLatest, pinToBottom]);

  /** The next step of the slide, in the window whose frames it uses. */
  const slide = useRef<{ view: Window; frame: number } | undefined>(undefined);
  useEffect(
    () => () => {
      slide.current?.view.cancelAnimationFrame(slide.current.frame);
      slide.current = undefined;
    },
    [],
  );
  /** Slide down to the bottom, wherever new output has moved it, then follow. */
  const slideToLatest = () => {
    const element = scroller.current;
    if (!element || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      followLatest();
      return;
    }
    slide.current?.view.cancelAnimationFrame(slide.current.frame);
    const view = windowOf(element);
    const from = element.scrollTop;
    let at = from;
    let startedAt: number | undefined;
    const step = (now: number) => {
      slide.current = undefined;
      // Something else scrolled, such as the reader: leave them there.
      if (Math.abs(element.scrollTop - at) > 1) return;
      startedAt ??= now;
      const progress = Math.min(1, (now - startedAt) / SLIDE_MS);
      const bottom = chat ? bottomOf(element) : element.scrollHeight - element.clientHeight;
      // Instant even where the page scrolls smoothly, as in the website's demo.
      element.scrollTo({
        top: from + (bottom - from) * (1 - (1 - progress) ** 3),
        behavior: "instant",
      });
      at = element.scrollTop;
      // Keeps `onScroll` from taking this for the reader's own scrolling.
      lastTop.current = at;
      if (progress === 1) followLatest();
      else slide.current = { view, frame: view.requestAnimationFrame(step) };
    };
    slide.current = { view, frame: view.requestAnimationFrame(step) };
  };

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    motion.current?.scrolled();
    const top = element.scrollTop;
    // A scroll event from restoring the saved position isn't a request to follow.
    if (top === lastTop.current) return;
    // Content growing below the viewport must not cancel following.
    const bottom = chat ? bottomOf(element) : element.scrollHeight - element.clientHeight;
    // Moved by content changing (a bubble going, the composer shrinking), not the reader.
    const handMade = held.current || performance.now() - scrolledByHand.current < HAND_SCROLL_MS;
    if (bottom - top <= 2) {
      if (!following) followLatest();
    } else if (following && !handMade) {
      pinToBottom();
      return;
    } else if (!following || top < lastTop.current - 1) {
      restored.current = true;
      if (following) setFollowing(false);
      // Write once scrolling settles. Leaving the transcript flushes a pending write.
      window.clearTimeout(positionTimer.current);
      positionTimer.current = window.setTimeout(() => {
        savePosition(element);
      }, 150);
    }
    lastTop.current = top;
  };

  if (detail.isPending) return <p className="text-[var(--text-muted)]">Loading…</p>;
  if (detail.isError) return <ErrorNotice error={apiErrorOf(detail.error)} />;

  const { eventWatch } = detail.data;
  const { session } = detail.data.summary;
  const agent = SESSION_PROVIDERS[session.provider].name;
  const active = isActive(session.state);
  const queueHeld = detail.data.queuedMessages.some((queued) => queued.sendError !== null);
  const pending = detail.data.approvals.filter((approval) => approval.status === "pending");

  return (
    <div
      className={
        arriving ? "session session-conversation session-arriving" : "session session-conversation"
      }
      ref={windowRef}
    >
      <div className="session-body">
        <div
          className={
            pending.length > 0 ? "session-scroll session-scroll-waiting" : "session-scroll"
          }
          ref={scroller}
          onScroll={onScroll}
          onWheel={byHand}
          onTouchMove={byHand}
          onPointerDown={hold}
          onKeyDown={byHand}
        >
          {session.endedAt !== null && (
            <Notice>
              <p>Ended {relativeTime(session.endedAt)}. Sending a follow-up reopens it.</p>
            </Notice>
          )}
          {detail.data.commands.kind === "unavailable" && (
            <Notice
              action={
                onNewSession && {
                  label: "New session",
                  size: "compact",
                  onClick: () => {
                    // What was typed here goes along, to an agent that can run it.
                    moveSessionDraft(sessionId, `new:${session.streamId}`, session.provider);
                    onNewSession();
                  },
                }
              }
            >
              <p>Can't run commands. {detail.data.commands.reason}</p>
            </Notice>
          )}

          <TaskProvenance task={session.task} />
          {session.executionPolicy.kind === "observation" && (
            <Disclosure title="Observation permissions">
              <p>
                Read-only files. No escalation, shell, browser or MergeTray writes. Selected HTTP
                MCP readers depend on server behavior and existing authentication.
              </p>
              <pre>{JSON.stringify(session.executionPolicy, null, 2)}</pre>
            </Disclosure>
          )}
          {detail.data.taskResult && (
            <Disclosure title={`Task result · ${detail.data.taskResult.status}`} variant="boxed">
              <p>Turn: {detail.data.taskResult.turnId ?? "Not started"}</p>
              {detail.data.taskResult.error && <p role="alert">{detail.data.taskResult.error}</p>}
              <pre>
                {detail.data.taskResult.value === null
                  ? detail.data.taskResult.output
                  : JSON.stringify(detail.data.taskResult.value, null, 2)}
              </pre>
            </Disclosure>
          )}
          <Disclosure title="Session context" className="session-context" variant="plain">
            <pre>{session.brief}</pre>
          </Disclosure>

          {replyToSend !== null && (
            <SendReplyDialog
              reply={replyToSend}
              recipients={recipients}
              onClose={() => {
                setReplyToSend(null);
              }}
            />
          )}
          <ol className="conversation">
            {/* One list, so a chat keeps a sent message in place as its turn is reported. */}
            {[
              ...detail.data.turns.map((turn, index, turns) => {
                const isCurrent = turn.turnId === session.currentTurnId;
                const previous = turns[index - 1];
                const turnProps = {
                  showDate: startsNewSitting(
                    previous ? (previous.completedAt ?? previous.startedAt) : null,
                    turn.startedAt,
                  ),
                  attached: cardsByTurn.get(turn.turnId)?.attached,
                  outcome: cardsByTurn.get(turn.turnId)?.outcome,
                  onSendReply: sendReply,
                  turn,
                  sessionId,
                  streamId: session.streamId,
                  readable: readTurnIds.has(turn.turnId),
                  unread: unreadTurnIds.has(turn.turnId),
                  onMarkRead: markTurnRead,
                  scroller,
                  records:
                    waitingByTurn.get(turn.turnId) ?? itemsByTurn.get(turn.turnId) ?? EMPTY_RECORDS,
                  questions: questionsByTurn.get(turn.turnId) ?? EMPTY_QUESTIONS,
                  active: active && isCurrent,
                  state: isCurrent ? session.state : ("idle" as const),
                  agent,
                  provider: session.provider,
                  hideError:
                    starting === null &&
                    turn === detail.data.turns.at(-1) &&
                    turn.error === session.stateDetail &&
                    (session.state === "failed" || session.state === "interrupted"),
                };
                return (
                  <li key={chat ? index : turn.turnId} id={`turn-${turn.turnId}`}>
                    <LiveConversationTurn
                      {...turnProps}
                      chat={chat}
                      liveStore={isCurrent ? liveStore : EMPTY_LIVE_STORE}
                      following={isCurrent && following}
                      onPinBottom={pinToBottom}
                    />
                  </li>
                );
              }),
              starting !== null && (
                <li key={chat ? detail.data.turns.length : "starting"}>
                  <LiveConversationTurn
                    chat={chat}
                    liveStore={EMPTY_LIVE_STORE}
                    following={false}
                    onPinBottom={pinToBottom}
                    showDate={startsNewSitting(
                      lastTurn ? (lastTurn.completedAt ?? lastTurn.startedAt) : null,
                      starting.turn.startedAt,
                    )}
                    onSendReply={undefined}
                    turn={starting.turn}
                    sessionId={sessionId}
                    streamId={session.streamId}
                    readable={false}
                    unread={false}
                    onMarkRead={markTurnRead}
                    scroller={scroller}
                    records={starting.records}
                    questions={EMPTY_QUESTIONS}
                    active
                    state="starting"
                    agent={agent}
                    provider={session.provider}
                    hideError={false}
                  />
                </li>
              ),
              sendingWords !== null && !saidLately(detail.data.items, sendingWords) && (
                <li key="sending-words">
                  <LiveWords words={sendingWords} />
                </li>
              ),
              liveWords !== null && liveWords.trim() !== "" && (
                <li key="live-words">
                  <LiveWords words={liveWords} />
                </li>
              ),
            ]}
          </ol>
          {detail.data.refillResumeAt !== null && (
            <div role="status">
              <p>We'll auto-resume at {absoluteDate(detail.data.refillResumeAt)}.</p>
              <Button
                variant="outline"
                size="compact"
                disabled={dispatch.isPending}
                onClick={() => {
                  dispatch.mutate({ type: "cancel_refill_resume", sessionId });
                }}
              >
                Cancel automatic resume
              </Button>
            </div>
          )}
          {session.state === "idle" && eventWatch?.status === "armed" && (
            <div role="status">
              <p>Waiting for {watchedTargets(eventWatch.filter)}.</p>
              <Button
                variant="outline"
                size="compact"
                disabled={dispatch.isPending}
                onClick={() => {
                  dispatch.mutate({ type: "cancel_event_watch", sessionId });
                }}
              >
                Cancel
              </Button>
            </div>
          )}
          {session.state === "idle" && eventWatch?.status === "stopped" && (
            <p role="status">{eventWatch.reason}</p>
          )}
          {starting === null &&
            session.stateDetail !== null &&
            (session.state === "failed" || session.state === "interrupted") && (
              <SessionFailureNotice
                provider={session.provider}
                error={session.stateDetail}
                tone={session.state === "failed" ? "danger" : "warning"}
                action={
                  session.state === "failed"
                    ? {
                        label: "Retry",
                        variant: "outline",
                        size: "compact",
                        disabled: dispatch.isPending,
                        onClick: () => {
                          const { current, picked, approvalChange } = resolveSessionChoice(
                            session,
                            configuredChoice,
                            readSessionDraft(sessionId).choice,
                          );
                          dispatch.mutate({
                            type: "retry_session",
                            ...approvalChange,
                            sessionId,
                            model: picked.model !== current.model ? picked.model : null,
                            effort: picked.effort !== current.effort ? picked.effort : null,
                          });
                        },
                      }
                    : undefined
                }
              />
            )}
        </div>
        {!following && (
          <Button variant="outline" size="compact" className="jump-latest" onClick={slideToLatest}>
            Latest ↓
          </Button>
        )}
      </div>

      <div className="session-footer">
        <PendingApprovals session={session} approvals={pending} />

        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}

        {onShowInCode && (
          <SessionFiles
            streamId={session.streamId}
            onShowInCode={onShowInCode}
            onShowComment={onShowComment}
          />
        )}

        {detail.data.queuedMessages.length > 0 && (
          <div className="queued-messages" aria-label="Queued messages">
            {detail.data.queuedMessages.map((queued) => (
              <div className="queued-message" key={queued.id}>
                <span className="queued-message-badge">
                  {queued.sendError !== null
                    ? "Held"
                    : !queueHeld &&
                        (active || (session.state === "idle" && session.endedAt === null))
                      ? "Queued"
                      : "Queued · paused"}
                </span>
                <span className="queued-message-text">
                  {queued.text ||
                    `${String(queued.files.length)} attached file${queued.files.length === 1 ? "" : "s"}`}
                </span>
                {queued.sendError !== null && !active && session.endedAt === null && (
                  <Button
                    size="compact"
                    disabled={dispatch.isPending}
                    onClick={() => {
                      dispatch.mutate({
                        type: "send_queued_message",
                        sessionId,
                        messageId: queued.id,
                      });
                    }}
                  >
                    Send again
                  </Button>
                )}
                <button
                  type="button"
                  className="queued-message-remove"
                  aria-label="Remove queued message"
                  disabled={dispatch.isPending}
                  onClick={() => {
                    dispatch.mutate({
                      type: "cancel_queued_message",
                      sessionId,
                      messageId: queued.id,
                    });
                  }}
                >
                  ×
                </button>
                {queued.sendError !== null && (
                  <p className="queued-message-error">{queued.sendError}</p>
                )}
              </div>
            ))}
          </div>
        )}
        <SessionComposerSection
          sessionId={sessionId}
          session={session}
          transcriptRef={transcriptRef}
          lastTurn={lastTurn}
          observedSuggestion={detail.data.suggestion}
          hasPendingApproval={pending.length > 0}
          hasWaiting={waiting.length > 0}
          sending={sending}
          configuredChoice={configuredChoice}
          agent={agent}
          agentLabel={agentLabel}
          hideOptions={hideOptions}
          hideHint={hideHint}
          autoFocus={autoFocus}
          onFollowLatest={followLatest}
          runsCommands={detail.data.commands.kind === "available"}
        />
      </div>
    </div>
  );
}

function resolveSessionChoice(
  session: Session,
  configuredChoice: SessionChoice | undefined,
  draftChoice: SessionChoice | null,
) {
  const current: SessionChoice = {
    model: session.model,
    effort: session.reasoningEffort,
    approvalLevel: session.approvalLevel ?? defaultApproval[session.provider],
  };
  const external: SessionChoice | null =
    configuredChoice === undefined
      ? null
      : {
          model: configuredChoice.model ?? current.model,
          effort: configuredChoice.effort ?? current.effort,
          approvalLevel: configuredChoice.approvalLevel ?? current.approvalLevel,
        };
  const picked = draftChoice ?? external ?? current;
  const approvalLevel =
    picked.approvalLevel !== current.approvalLevel ? picked.approvalLevel : undefined;
  const approvalChange = approvalLevel === undefined ? {} : { approvalLevel };
  return { current, picked, approvalLevel, approvalChange };
}

/** Isolates draft keystrokes and suggestion state from the transcript above it. */
const SessionComposerSection = memo(function SessionComposerSection({
  sessionId,
  session,
  transcriptRef,
  lastTurn,
  observedSuggestion,
  hasPendingApproval,
  hasWaiting,
  sending,
  configuredChoice,
  agent,
  agentLabel,
  hideOptions,
  hideHint,
  autoFocus,
  onFollowLatest,
  runsCommands,
}: {
  sessionId: SessionId;
  session: Session;
  transcriptRef: RefObject<{
    turns: readonly SessionTurn[];
    items: readonly SessionItemRecord[];
  }>;
  lastTurn: SessionTurn | undefined;
  observedSuggestion: SessionSuggestion | null;
  hasPendingApproval: boolean;
  hasWaiting: boolean;
  sending: boolean;
  configuredChoice: SessionChoice | undefined;
  agent: string;
  agentLabel: string | undefined;
  hideOptions: boolean;
  hideHint: boolean;
  autoFocus: boolean;
  onFollowLatest: () => void;
  runsCommands: boolean;
}) {
  const dispatch = useDispatch();
  const [{ draft, files, choice }, setComposer] = useSessionDraft(sessionId);
  const readyForSuggestion =
    !dispatch.isPending &&
    !hasWaiting &&
    session.state === "idle" &&
    session.endedAt === null &&
    lastTurn?.status === "completed" &&
    !hasPendingApproval &&
    draft === "" &&
    files.length === 0;
  const codex = session.provider === "codex";
  const canSuggest = readyForSuggestion && codex;
  const suggestion = useSessionSuggestion(sessionId, lastTurn?.turnId, canSuggest);
  const composerSuggestion =
    readyForSuggestion && observedSuggestion?.turnId === lastTurn.turnId
      ? observedSuggestion
      : canSuggest &&
          suggestion.data?.type === "session_suggestion" &&
          suggestion.data.text !== null
        ? { turnId: suggestion.data.turnId, text: suggestion.data.text }
        : undefined;
  const setDraft = (nextDraft: string) => {
    setComposer((value) => ({ ...value, draft: nextDraft }));
  };
  const setFiles = (nextFiles: SetStateAction<string[]>) => {
    setComposer((value) => ({
      ...value,
      files: typeof nextFiles === "function" ? nextFiles(value.files) : nextFiles,
    }));
  };
  const setChoice = (nextChoice: SessionChoice | null) => {
    setComposer((value) => ({ ...value, choice: nextChoice }));
  };
  const { current, picked, approvalLevel, approvalChange } = resolveSessionChoice(
    session,
    configuredChoice,
    choice,
  );
  const observation = session.executionPolicy.kind === "observation";
  const active = isActive(session.state);
  const steerable = session.provider !== "antigravity";

  const queue = () => {
    if (dispatch.isPending || !active || (draft.trim() === "" && files.length === 0)) return;
    onFollowLatest();
    dispatch.mutate(
      { type: "queue_session_message", sessionId, text: draft, files },
      {
        onError: () => {
          setComposer((value) => ({
            draft: value.draft || draft,
            files: value.files.length ? value.files : files,
            choice: value.choice ?? choice,
          }));
        },
      },
    );
    setComposer(() => ({ draft: "", files: [], choice: null }));
  };

  const send = () => {
    if (dispatch.isPending || sending || (draft.trim() === "" && files.length === 0)) return;
    if (active && !steerable) {
      queue();
      return;
    }
    onFollowLatest();
    const steers = active ? session.currentTurnId : null;
    const { turns, items } = transcriptRef.current;
    const pendingId = pendingMessages.add(sessionId, {
      text: promptText(draft, files),
      steers,
      known: new Set(
        steers === null ? turns.map((turn) => turn.turnId) : items.map((record) => record.itemId),
      ),
    });
    // The promise settles even after this view unmounts, unlike mutate's callbacks.
    dispatch
      .mutateAsync(
        active
          ? { type: "steer_session", sessionId, text: draft, files }
          : {
              type: "send_follow_up",
              ...approvalChange,
              sessionId,
              text: draft,
              files,
              model: picked.model !== current.model ? picked.model : null,
              effort: picked.effort !== current.effort ? picked.effort : null,
            },
      )
      .then((outcome) => {
        pendingMessages.accept(
          sessionId,
          pendingId,
          outcome.type === "session_updated" ? outcome.session.currentTurnId : null,
        );
        if (!active) rememberApproval(session.provider, approvalLevel);
      })
      .catch(() => {
        pendingMessages.remove(sessionId, pendingId);
        setComposer((value) => ({
          draft: value.draft || draft,
          files: value.files.length ? value.files : files,
          choice: value.choice ?? choice,
        }));
      });
    setComposer(() => ({ draft: "", files: [], choice: null }));
  };

  return (
    <>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {canSuggest && suggestion.isError && <ErrorNotice error={apiErrorOf(suggestion.error)} />}
      <SessionComposer
        streamId={session.streamId}
        provider={session.provider}
        suggestion={composerSuggestion}
        text={draft}
        onTextChange={setDraft}
        files={files}
        setFiles={setFiles}
        choice={picked}
        observation={observation || session.executionPolicy.kind === "worktree_only"}
        approvalHint={
          approvalLevel === undefined
            ? undefined
            : codex
              ? "Applies on the next turn."
              : `${agent} restarts for the next turn.`
        }
        onChoiceChange={setChoice}
        onSubmit={send}
        onQueue={active && steerable && !WEBSITE_DEMO ? queue : undefined}
        placeholder={
          active
            ? steerable
              ? `Steer ${agentLabel ?? agent}…`
              : `Queue for ${agentLabel ?? agent}…`
            : agentLabel !== undefined
              ? `Ask ${agentLabel}…`
              : `Send a follow-up to ${agent}…`
        }
        label="Follow-up"
        action={
          active
            ? steerable
              ? `Steer ${agentLabel ?? agent}`
              : `Queue for ${agentLabel ?? agent}`
            : "Send follow-up"
        }
        disabled={dispatch.isPending || sending}
        submitting={
          sending || (dispatch.isPending && dispatch.variables.type !== "interrupt_session")
        }
        interrupting={dispatch.isPending && dispatch.variables.type === "interrupt_session"}
        allowDefault={false}
        autoFocus={autoFocus}
        hideOptions={hideOptions}
        hideHint={hideHint}
        modelDisabled={active}
        onInterrupt={
          active && session.state !== "starting" && session.endedAt === null
            ? () => {
                dispatch.mutate({ type: "interrupt_session", sessionId });
              }
            : undefined
        }
        interruptDisabled={dispatch.isPending}
        toolbar={
          session.executionPolicy.kind === "worktree_only" ? (
            <span className="composer-permissions">
              {session.approvalLevel === "antigravity_full_access"
                ? "Automatic · Full access"
                : runsCommands
                  ? "Automatic · Worktree only"
                  : "Automatic · Worktree only · No commands"}
            </span>
          ) : observation ? (
            <span className="composer-permissions">Observation only</span>
          ) : null
        }
      />
    </>
  );
});

function sameShallowArray<T>(a: readonly T[], b: readonly T[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

type LiveConversationTurnProps = Omit<ComponentProps<typeof ConversationTurn>, "live"> & {
  liveStore: LiveStore;
  following: boolean;
  onPinBottom: () => void;
};

function sameLiveTurnProps(
  prev: LiveConversationTurnProps,
  next: LiveConversationTurnProps,
): boolean {
  return (
    prev.liveStore === next.liveStore &&
    prev.following === next.following &&
    prev.onPinBottom === next.onPinBottom &&
    prev.turn === next.turn &&
    prev.sessionId === next.sessionId &&
    prev.streamId === next.streamId &&
    prev.readable === next.readable &&
    prev.unread === next.unread &&
    prev.onMarkRead === next.onMarkRead &&
    prev.scroller === next.scroller &&
    sameShallowArray(prev.records, next.records) &&
    sameShallowArray(prev.questions, next.questions) &&
    prev.active === next.active &&
    prev.state === next.state &&
    prev.agent === next.agent &&
    prev.hideError === next.hideError &&
    prev.provider === next.provider &&
    prev.attached === next.attached &&
    prev.outcome === next.outcome &&
    prev.onSendReply === next.onSendReply &&
    prev.showDate === next.showDate &&
    prev.chat === next.chat
  );
}

/** Subscribes only the active turn to live streaming deltas so the composer and older turns stay still. */
const LiveConversationTurn = memo(function LiveConversationTurn({
  liveStore,
  following,
  onPinBottom,
  ...props
}: LiveConversationTurnProps) {
  const live = useSyncExternalStore(liveStore.subscribe, liveStore.snapshot, () => EMPTY_LIVE);
  useEffect(() => {
    if (liveStore !== EMPTY_LIVE_STORE && following) onPinBottom();
  }, [liveStore, live, following, onPinBottom]);
  return <ConversationTurn {...props} live={live} />;
}, sameLiveTurnProps);

type TranscriptEntry =
  | { id: string; item: SessionItem; live: boolean; time: number }
  | { id: string; question: Approval; time: number };

interface StreamingRecord {
  itemId: string;
  turnId: string;
  item: { readonly type: "agent_message"; readonly text: string; readonly finalAnswer: false };
  completedAt: number;
  live: true;
}

function groupEntries(entries: readonly TranscriptEntry[]): TranscriptEntry[][] {
  const groups: TranscriptEntry[][] = [];
  for (const entry of entries) {
    const last = groups.at(-1);
    if (isToolEntry(entry) && last?.[0] && isToolEntry(last[0])) last.push(entry);
    else groups.push([entry]);
  }
  return groups;
}

interface ActivityGroupDisclosureProps {
  group: readonly TranscriptEntry[];
  disclosureKey: string;
  agent: string;
}

function sameActivityGroupProps(
  prev: ActivityGroupDisclosureProps,
  next: ActivityGroupDisclosureProps,
): boolean {
  if (
    prev.disclosureKey !== next.disclosureKey ||
    prev.agent !== next.agent ||
    prev.group.length !== next.group.length
  ) {
    return false;
  }
  for (let i = 0; i < prev.group.length; i += 1) {
    const a = prev.group[i];
    const b = next.group[i];
    if (a === undefined || b === undefined) return false;
    if (a.id !== b.id) return false;
    if ("item" in a && "item" in b) {
      if (a.item !== b.item || a.live !== b.live) return false;
    } else if ("question" in a && "question" in b) {
      if (a.question !== b.question) return false;
    } else {
      return false;
    }
  }
  return true;
}

/** Memoized tool-call group so settled groups stay still while live text or later steps arrive. */
const ActivityGroupDisclosure = memo(function ActivityGroupDisclosure({
  group,
  disclosureKey,
  agent,
}: ActivityGroupDisclosureProps) {
  const first = group[0];
  if (!first) return null;
  const items = group.flatMap((entry) => ("item" in entry ? [entry.item] : []));
  const anyLive = group.some((entry) => "item" in entry && entry.live);
  return (
    <li>
      <Disclosure
        title={
          <span className={anyFailed(items) ? "activity-title failed" : "activity-title"}>
            {describeActivity(items)}
          </span>
        }
        defaultOpen={anyLive || anyFailed(items)}
        openStorageKey={`${disclosureKey}.group.${first.id}`}
        className="activity-group"
      >
        {() => (
          <ol className="transcript transcript-tool-calls">
            {group.map(
              (entry) =>
                "item" in entry && (
                  <li key={entry.id} className={entry.live ? "transcript-live" : undefined}>
                    <TranscriptItem
                      item={entry.item}
                      agent={agent}
                      openStorageKey={`${disclosureKey}.item.${entry.id}`}
                    />
                  </li>
                ),
            )}
          </ol>
        )}
      </Disclosure>
    </li>
  );
}, sameActivityGroupProps);

/** Mounted only while a turn's work disclosure is open, so collapsed turns build no step tree. */
const TurnWorkBody = memo(function TurnWorkBody({
  activity,
  answeredQuestions,
  running,
  streaming,
  chat,
  active,
  state,
  agent,
  disclosureKey,
}: {
  activity: readonly SessionItemRecord[];
  answeredQuestions: readonly Approval[];
  running: readonly (readonly [string, SessionItem])[];
  streaming: readonly StreamingRecord[];
  chat: boolean;
  active: boolean;
  state: SessionState;
  agent: string;
  disclosureKey: string;
}) {
  const settledGroups = useMemo(() => {
    const settled: TranscriptEntry[] = [
      ...activity.map((record) => ({
        id: record.itemId,
        item: record.item,
        live: false,
        time: record.completedAt,
      })),
      // An open question is answered in the form below the transcript; it joins
      // the transcript once it's answered or no longer waiting.
      ...answeredQuestions.map((question) => ({
        id: question.id,
        question,
        time: question.createdAt,
      })),
    ].sort((a, b) => a.time - b.time);
    return groupEntries(settled);
  }, [activity, answeredQuestions]);

  const liveEntries: TranscriptEntry[] = [
    ...running.map(([id, item]) => ({ id, item, live: true, time: Number.MAX_SAFE_INTEGER })),
    ...(chat ? [] : streaming).map(({ itemId, item, completedAt }) => ({
      id: itemId,
      item,
      live: true,
      time: completedAt,
    })),
  ];

  // Keep settled group array references intact whenever live entries do not extend them.
  let groups: readonly (readonly TranscriptEntry[])[] = settledGroups;
  if (liveEntries.length > 0) {
    const merged: (readonly TranscriptEntry[])[] = [...settledGroups];
    for (const entry of liveEntries) {
      const last = merged.at(-1);
      if (isToolEntry(entry) && last?.[0] && isToolEntry(last[0])) {
        merged[merged.length - 1] = [...last, entry];
      } else {
        merged.push([entry]);
      }
    }
    groups = merged;
  }

  const hasEntries = settledGroups.length > 0 || liveEntries.length > 0;

  return (
    <ol className="transcript">
      {groups.map((group) => {
        const first = group[0];
        if (first && isToolEntry(first)) {
          return (
            <ActivityGroupDisclosure
              key={first.id}
              group={group}
              disclosureKey={disclosureKey}
              agent={agent}
            />
          );
        }
        return group.map((entry) => (
          <li
            key={entry.id}
            className={"item" in entry && entry.live ? "transcript-live" : undefined}
          >
            {"question" in entry ? (
              <div className="approval">
                <strong>{agent} asked</strong>
                <p>
                  {entry.question.request.questions
                    .map((question) => question.question)
                    .join(" · ")}
                </p>
                <span>
                  {entry.question.status === "accepted"
                    ? "Answered"
                    : "No longer waiting for an answer"}
                </span>
              </div>
            ) : (
              <TranscriptItem
                item={entry.item}
                agent={agent}
                live={entry.live}
                openStorageKey={`${disclosureKey}.item.${entry.id}`}
              />
            )}
          </li>
        ));
      })}
      {!chat && active && !hasEntries && (
        <li className="transcript-pending" aria-live="polite">
          {state === "starting" ? `Starting ${agent}…` : "Thinking…"}
        </li>
      )}
    </ol>
  );
});

/** Keep the answer in view and the work that led to it one click away. */
const ConversationTurn = memo(function ConversationTurn({
  turn,
  sessionId,
  streamId,
  readable,
  unread,
  onMarkRead,
  scroller,
  records,
  questions,
  live,
  active,
  state,
  agent,
  hideError,
  provider,
  attached,
  outcome,
  onSendReply,
  showDate,
  chat,
}: {
  /** Give every message its own bubble, and keep only the work in the steps. */
  chat: boolean;
  /** Date the turn: off when it follows closely on the one before. */
  showDate: boolean;
  /** Shown under the prompt: the comments an addressing run was given. */
  attached?: ReactNode;
  /** Shown after the reply: what a review round found. */
  outcome?: ReactNode;
  onSendReply: ((text: string) => void) | undefined;
  turn: SessionTurn;
  sessionId: SessionId;
  streamId: StreamId;
  readable: boolean;
  unread: boolean;
  onMarkRead: (streamId: StreamId, turnId: string) => void;
  scroller: RefObject<HTMLDivElement | null>;
  records: SessionItemRecord[];
  questions: Approval[];
  live: Live;
  active: boolean;
  state: SessionState;
  agent: string;
  hideError: boolean;
  provider: SessionProvider;
}) {
  const outputEnd = useRef<HTMLDivElement>(null);
  // One automatic acknowledgment per mount. An explicit Mark unread stays unread.
  const acknowledged = useRef(false);
  const settled = useMemo(() => {
    const prompts: SessionItemRecord[] = [];
    const images: SessionItemRecord[] = [];
    const output: SessionItemRecord[] = [];
    const warnings: SessionItemRecord[] = [];
    // Dingus's quick spoken reaction: right after the prompt, before the work.
    const acknowledgements: SessionItemRecord[] = [];
    const changes: SessionItemRecord[] = [];
    const activity: SessionItemRecord[] = [];
    // In a chat: what was said after the prompt, in order.
    const baseSaid: (SessionItemRecord & { live?: true })[] = [];
    const questionItems = new Set(questions.map((question) => question.request.itemId));
    const recorded = new Set<string>();
    let hasOutput = false;
    let fileChanges = 0;
    let observed = false;
    for (const record of records) {
      recorded.add(record.itemId);
      const { item } = record;
      if (item.type === "agent_message" && item.finalAnswer) hasOutput = true;
      if (questionItems.has(record.itemId)) continue;
      // An agent can finish a message with nothing in it, which would look like it's still typing.
      if (chat && item.type === "agent_message" && item.text.trim() === "") continue;
      if (item.type === "user_message") {
        if (prompts.length === 0) prompts.push(record);
        else (chat ? baseSaid : activity).push(record);
      } else if (item.type === "warning") warnings.push(record);
      else if (item.type === "acknowledgement") acknowledgements.push(record);
      // Images sit above the work so live activity streams below them.
      else if (item.type === "tool_image") images.push(record);
      else if (item.type === "agent_message" && (item.finalAnswer || chat)) {
        if (item.finalAnswer) output.push(record);
        if (chat) baseSaid.push(record);
      } else if (item.type === "file_change" || item.type === "turn_diff") {
        changes.push(record);
        if (item.type === "file_change") fileChanges += 1;
        else observed = true;
      } else activity.push(record);
    }
    const answeredQuestions = questions.filter((question) => question.status !== "pending");
    const hasPendingQuestion = answeredQuestions.length < questions.length;
    const settledTotals = changeTotals(changes.map((record) => record.item));
    return {
      prompts,
      images,
      output,
      warnings,
      acknowledgements,
      changes,
      activity,
      baseSaid,
      questionItems,
      recorded,
      hasOutput,
      answeredQuestions,
      hasPendingQuestion,
      settledTotals,
      steps: activity.length + fileChanges,
      observed,
    };
  }, [records, questions, chat]);
  const {
    prompts,
    images,
    output,
    warnings,
    acknowledgements,
    changes,
    activity,
    baseSaid,
    questionItems,
    recorded,
    hasOutput,
    answeredQuestions,
    hasPendingQuestion,
    settledTotals,
    steps,
    observed,
  } = settled;
  useEffect(() => {
    if (readable && !unread) acknowledged.current = true;
    const end = outputEnd.current;
    if (!end || !readable || !unread || !hasOutput) return;
    const root = scroller.current;
    if (!root) return;
    const view = windowOf(root);
    const doc = view.document;
    const acknowledge = () => {
      const outputRect = end.getBoundingClientRect();
      const viewport = root.getBoundingClientRect();
      if (
        outputRect.bottom <= Math.max(viewport.top, 0) ||
        outputRect.top >= Math.min(viewport.bottom, view.innerHeight) ||
        !doc.hasFocus() ||
        doc.visibilityState !== "visible" ||
        closestDialog(doc.activeElement) ||
        acknowledged.current
      )
        return;
      acknowledged.current = true;
      onMarkRead(streamId, turn.turnId);
    };
    const observer = new view.IntersectionObserver(acknowledge, {
      root,
      threshold: 0,
    });
    observer.observe(end);
    root.addEventListener("scroll", acknowledge);
    view.addEventListener("focus", acknowledge);
    doc.addEventListener("visibilitychange", acknowledge);
    doc.addEventListener("focusin", acknowledge);
    return () => {
      observer.disconnect();
      root.removeEventListener("scroll", acknowledge);
      view.removeEventListener("focus", acknowledge);
      doc.removeEventListener("visibilitychange", acknowledge);
      doc.removeEventListener("focusin", acknowledge);
    };
  }, [readable, unread, hasOutput, scroller, streamId, turn.turnId, onMarkRead]);
  // A finished message is recorded a moment before its live text goes.
  const streaming: StreamingRecord[] =
    active && live.streaming.size > 0
      ? [...live.streaming.entries()]
          .filter(([id, text]) => text !== "" && !questionItems.has(id) && !recorded.has(id))
          .map(([itemId, text]) => ({
            itemId,
            turnId: turn.turnId,
            item: { type: "agent_message", text, finalAnswer: false } as const,
            completedAt: Number.MAX_SAFE_INTEGER,
            live: true as const,
          }))
      : [];
  const running =
    active && live.running.size > 0
      ? [...live.running.entries()].filter(([id]) => !questionItems.has(id) && !recorded.has(id))
      : [];
  const hasEntries =
    activity.length > 0 ||
    answeredQuestions.length > 0 ||
    running.length > 0 ||
    (!chat && streaming.length > 0);
  // Waiting on a person before any activity: an open list would be empty
  // space, since the question or approval shows below the transcript.
  const nothingYet = !hasEntries && state === "waiting_for_input";
  const hasRunningChanges = running.some(
    ([, item]) => item.type === "file_change" || item.type === "turn_diff",
  );
  const totals = hasRunningChanges
    ? changeTotals([...changes.map((record) => record.item), ...running.map(([, item]) => item)])
    : settledTotals;
  const duration = formatDuration((turn.completedAt ?? turn.startedAt) - turn.startedAt);
  const writing = streaming.length > 0;
  const latest = running.at(-1)?.[1];
  const label = active
    ? SESSION_STATE_LABEL[state]
    : turn.status === "completed"
      ? `Worked for ${duration}`
      : turn.status === "failed"
        ? "Turn failed"
        : "Interrupted";
  const hint =
    active && state === "working"
      ? latest
        ? activityHint(latest)
        : writing
          ? "Writing"
          : "Thinking"
      : null;
  const meta = [
    !active && steps > 0 ? `${String(steps)} ${steps === 1 ? "step" : "steps"}` : null,
    totals.files > 0 ? (observed ? filesLabel(totals.files) : "Reported edits") : null,
  ].filter((part): part is string => part !== null);
  const hasCounts = totals.additions > 0 || totals.deletions > 0;
  // A chat's dots say it's thinking, so its steps show once there are some.
  const hasWork =
    !chat || hasEntries || meta.length > 0 || hasCounts || (!active && turn.status !== "completed");
  const disclosureKey = `mergetray.sessionDisclosure.${sessionId}.${turn.turnId}`;
  // Keyed by order, not by item: the dots become the reply, and a sent message
  // becomes its record, without leaving the screen.
  const chatBubbles: ReactNode[] = [];
  if (chat) {
    const said = streaming.length > 0 ? [...baseSaid, ...streaming] : baseSaid;
    let prompted = 0;
    let replied = 0;
    const bubble = (text: string | null, more: boolean, actions?: ReactNode) => (
      <ChatReply
        key={`reply-${String(replied)}`}
        text={text}
        live={more}
        first={replied === 0}
        agent={agent}
      >
        {actions}
      </ChatReply>
    );
    for (const record of said) {
      const { item } = record;
      if (item.type === "agent_message") {
        chatBubbles.push(
          bubble(
            item.text,
            record.live === true,
            item.finalAnswer && (
              <ReplyActions
                text={item.text}
                onSendReply={onSendReply}
                finishedAt={record === output.at(-1) ? turn.completedAt : null}
                startedAt={turn.startedAt}
              />
            ),
          ),
        );
        replied += 1;
      } else {
        prompted += 1;
        chatBubbles.push(
          <TranscriptItem key={`prompt-${String(prompted)}`} item={item} agent={agent} />,
        );
      }
    }
    const last = said.at(-1)?.item;
    const answered = last?.type === "agent_message" && last.finalAnswer;
    if (
      active &&
      !answered &&
      streaming.length === 0 &&
      (state === "starting" || state === "working")
    )
      chatBubbles.push(bubble(null, true));
  }
  return (
    <section
      className="conversation-turn"
      aria-label={`Turn started ${absoluteDate(turn.startedAt)}`}
    >
      {showDate && <StartTime at={turn.startedAt} />}
      {prompts.map((record) => (
        <TranscriptItem key={chat ? "prompt" : record.itemId} item={record.item} agent={agent} />
      ))}
      {acknowledgements.map((record) => (
        <TranscriptItem key={record.itemId} item={record.item} agent={agent} />
      ))}
      {attached}
      {warnings.map((record) => (
        <TranscriptItem key={record.itemId} item={record.item} agent={agent} />
      ))}
      {images.map((record) => (
        <TranscriptItem key={record.itemId} item={record.item} agent={agent} />
      ))}
      {hasWork && (
        <Disclosure
          // Remount when activity first arrives, so it opens then.
          key={chat ? "work" : `${turn.status}-${String(nothingYet)}`}
          openStorageKey={`${disclosureKey}.work`}
          title={
            <span className="work-label">
              {active && <span className="working-dot" />}
              <span className="work-title">{label}</span>
              {hint !== null && <span className="work-hint">{hint}</span>}
            </span>
          }
          trailing={
            meta.length > 0 || hasCounts ? (
              <span className="work-meta">
                {meta.map((part) => (
                  <span key={part}>{part}</span>
                ))}
                <DiffCounts totals={totals} />
              </span>
            ) : undefined
          }
          className={active ? "turn-work turn-work-active" : "turn-work"}
          defaultOpen={
            !chat &&
            !nothingYet &&
            // The website's demo keeps a finished turn's steps open, so the
            // conversation doesn't jump as the turn ends.
            (WEBSITE_DEMO || active || !hasOutput || hasPendingQuestion)
          }
        >
          {() => (
            <TurnWorkBody
              activity={activity}
              answeredQuestions={answeredQuestions}
              running={running}
              streaming={streaming}
              chat={chat}
              active={active}
              state={state}
              agent={agent}
              disclosureKey={disclosureKey}
            />
          )}
        </Disclosure>
      )}
      {chat
        ? chatBubbles
        : output.map((record, index) => (
            <TranscriptItem
              key={record.itemId}
              item={record.item}
              agent={agent}
              onSendReply={onSendReply}
              // The last answer carries when the turn finished.
              finishedAt={index === output.length - 1 ? turn.completedAt : null}
              startedAt={turn.startedAt}
            />
          ))}
      {outcome}
      <div id={`output-${turn.turnId}`} ref={outputEnd} style={{ height: 1 }} />

      {turn.error && !hideError && (
        <SessionFailureNotice tone="danger" provider={provider} error={turn.error} />
      )}
      {output.length === 0 && turn.completedAt !== null && (
        <TurnTime className="turn-finished" at={turn.completedAt} reference={turn.startedAt} />
      )}
    </section>
  );
});

/** Whether one of the person's last few messages is `words`, so it needn't show twice. */
function saidLately(records: readonly SessionItemRecord[], words: string): boolean {
  const plain = (text: string) => text.trim().replace(/\s+/g, " ").toLowerCase();
  const wanted = plain(words);
  let checked = 0;
  for (let i = records.length - 1; i >= 0 && checked < 3; i--) {
    const item = records[i]?.item;
    if (item?.type !== "user_message") continue;
    checked += 1;
    if (plain(item.text) === wanted) return true;
  }
  return false;
}

/** What the person is saying right now, as their bubble, before it's sent. */
export function LiveWords({ words }: { words: string }) {
  return (
    <section className="conversation-turn" aria-live="polite">
      <div className="message message-user message-live">
        <span className="message-author">You</span>
        <div className="prompt-content">
          <Prose text={words} />
        </div>
      </div>
    </section>
  );
}

/** When a turn started, dated unless it's today. */
function StartTime({ at }: { at: number }) {
  // Re-renders at midnight, so yesterday's stamps gain their date.
  const today = useToday();
  return <TurnTime className="turn-date" at={at} reference={today} />;
}

/**
 * A short stamp with the full date on hover. It drops the date when `at` is
 * on the same day as `reference`: today for a start, the turn's start for a
 * finish, so a reply never repeats the date its turn already shows.
 */
function TurnTime({
  at,
  reference,
  className,
}: {
  at: number;
  reference: number;
  className: string;
}) {
  return (
    <time className={className} dateTime={new Date(at).toISOString()} title={absoluteDate(at)}>
      {shortDate(at, reference)}
    </time>
  );
}

function isToolEntry(entry: { item?: SessionItem; question?: Approval }): boolean {
  return (
    entry.item !== undefined && ["command", "tool_call", "web_search"].includes(entry.item.type)
  );
}

/** What the agent is doing right now, from its latest step. */
function activityHint(item: SessionItem): string | null {
  switch (item.type) {
    case "command":
      return item.description === null ? `Running ${item.command}` : `Running: ${item.description}`;
    case "tool_call":
      return describeToolInProgress(item.name, item.detail);
    case "web_search":
      return `Searching for ${item.query}`;
    case "file_change":
      return `Editing ${item.changes.map((change) => splitPath(change.path).name).join(", ")}`;
    case "reasoning":
      return "Thinking";
    case "agent_message":
      return "Writing";
    case "plan":
    case "warning":
    case "acknowledgement":
    case "user_message":
    case "tool_image":
    case "turn_diff":
      return null;
  }
}

function DiffCounts({ totals }: { totals: Pick<ChangeTotals, "additions" | "deletions"> }) {
  if (totals.additions === 0 && totals.deletions === 0) return null;
  return (
    <span
      className="diff-counts"
      aria-label={`${String(totals.additions)} added, ${String(totals.deletions)} removed`}
    >
      {(totals.additions > 0 || totals.deletions === 0) && (
        <span className="diff-add">+{totals.additions}</span>
      )}
      {totals.deletions > 0 && <span className="diff-delete">−{totals.deletions}</span>}
    </span>
  );
}

/** A session's open approvals and questions, answered in place. */
export function PendingApprovals({
  session,
  approvals,
}: {
  session: Session;
  approvals: readonly Approval[];
}) {
  if (approvals.length === 0) return null;
  const agent = SESSION_PROVIDERS[session.provider].name;
  const canApproveForSession = session.provider === "codex" || session.provider === "antigravity";
  return (
    <div className="session-pending">
      {approvals.map((approval) =>
        approval.kind === "question" ? (
          <QuestionCard key={approval.id} approval={approval} agent={agent} />
        ) : (
          <ApprovalCard
            key={approval.id}
            approval={approval}
            agent={agent}
            canApproveForSession={canApproveForSession}
          />
        ),
      )}
    </div>
  );
}

function ApprovalCard({
  approval,
  agent,
  canApproveForSession,
  onSubmitted,
}: {
  approval: Approval;
  agent: string;
  canApproveForSession: boolean;
  onSubmitted?: (() => void) | undefined;
}) {
  const dispatch = useDispatch();
  const decide = (decision: ApprovalDecision) => {
    onSubmitted?.();
    dispatch.mutate({ type: "resolve_approval", approvalId: approval.id, decision });
  };
  const { request } = approval;
  const workflowChange = approval.kind === "workflow_change";
  const contextImage = approval.kind === "context_image";
  const singleApproval = workflowChange || contextImage;
  const what = workflowChange
    ? (request.reason ?? "Approve workflow change?")
    : contextImage
      ? (request.reason ?? "Copy an image outside the worktree into this stream’s context?")
      : approval.kind === "command"
        ? `${agent} wants to run a command`
        : approval.kind === "file_change"
          ? `${agent} wants to change files`
          : `${agent} wants more permissions`;
  return (
    <section className="approval" aria-label="Approval needed">
      <strong>{what}</strong>
      <div className="approval-body">
        {request.command !== null && <pre className="approval-command">{request.command}</pre>}
        {request.path !== null && <pre className="approval-command">{request.path}</pre>}
        {!singleApproval && request.reason !== null && (
          <p className="text-[var(--text-muted)]">{request.reason}</p>
        )}
        {request.cwd !== null && (
          <p className="approval-cwd text-[var(--text-muted)] mono">in {request.cwd}</p>
        )}
        {request.permissions !== null && (
          <pre className="approval-command">{JSON.stringify(request.permissions, null, 2)}</pre>
        )}
        {request.configuration !== null && (
          <details>
            <summary>Review change</summary>
            <pre className="approval-command">{JSON.stringify(request.configuration, null, 2)}</pre>
          </details>
        )}
      </div>
      <div className="row approval-actions">
        <Button
          loading={
            dispatch.isPending &&
            dispatch.variables.type === "resolve_approval" &&
            dispatch.variables.decision === "accept"
          }
          variant="solid"
          size="compact"
          disabled={dispatch.isPending}
          onClick={() => {
            decide("accept");
          }}
        >
          {canApproveForSession && !singleApproval ? "Approve once" : "Approve"}
        </Button>
        {canApproveForSession && !singleApproval && (
          <Button
            loading={
              dispatch.isPending &&
              dispatch.variables.type === "resolve_approval" &&
              dispatch.variables.decision === "accept_for_session"
            }
            variant="outline"
            size="compact"
            disabled={dispatch.isPending}
            onClick={() => {
              decide("accept_for_session");
            }}
            title="Approve, and don't ask again for similar requests in this session"
          >
            Approve for session
          </Button>
        )}
        <Button
          loading={
            dispatch.isPending &&
            dispatch.variables.type === "resolve_approval" &&
            dispatch.variables.decision === "decline"
          }
          variant="outline"
          size="compact"
          disabled={dispatch.isPending}
          onClick={() => {
            decide("decline");
          }}
        >
          Decline
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </section>
  );
}

interface QuestionDraft {
  chosen: Record<string, string[]>;
  other: Record<string, boolean>;
  typed: Record<string, string>;
}

// Tool switches remount the form. Keep unsent answers in memory by approval.
const questionDrafts = new Map<Approval["id"], QuestionDraft>();

function QuestionCard({
  approval,
  agent,
  onSubmitted,
}: {
  approval: Approval;
  agent: string;
  onSubmitted?: (() => void) | undefined;
}) {
  const dispatch = useDispatch();
  // Chosen option labels per question, and typed "Other" text when it's on.
  const [draft, setDraft] = useState(
    () => questionDrafts.get(approval.id) ?? { chosen: {}, other: {}, typed: {} },
  );
  const { chosen, other, typed } = draft;
  const saveDraft = (change: Partial<QuestionDraft>) => {
    const next = { ...draft, ...change };
    questionDrafts.set(approval.id, next);
    setDraft(next);
  };
  const questions = approval.request.questions;
  const answerTo = (id: string, hasOptions: boolean) => {
    const text = typed[id]?.trim() ?? "";
    const writeIn = !hasOptions || other[id] ? (text ? [text] : []) : [];
    return [...(chosen[id] ?? []), ...writeIn];
  };
  const ready =
    questions.length > 0 &&
    questions.every((question) => answerTo(question.id, question.options !== null).length > 0);
  return (
    <form
      className="approval"
      aria-label={`${agent} question`}
      onSubmit={(event) => {
        event.preventDefault();
        if (!ready) return;
        onSubmitted?.();
        void dispatch
          .mutateAsync({
            type: "answer_session_question",
            approvalId: approval.id,
            answers: Object.fromEntries(
              questions.map((question) => [
                question.id,
                answerTo(question.id, question.options !== null),
              ]),
            ),
          })
          .then(
            () => {
              questionDrafts.delete(approval.id);
            },
            () => undefined,
          );
      }}
    >
      <strong>{agent} has a question</strong>
      <div className="approval-body">
        {questions.map((question) => (
          <Field key={question.id} label={question.header} required>
            <Prose text={question.question} />
            {question.options && question.multiSelect && (
              <div className="flex flex-col gap-2">
                {question.options.map((option) => (
                  <Checkbox
                    key={option.label}
                    label={option.label}
                    description={option.description}
                    checked={chosen[question.id]?.includes(option.label) ?? false}
                    onChange={(checked) => {
                      const rest = (chosen[question.id] ?? []).filter(
                        (label) => label !== option.label,
                      );
                      saveDraft({
                        chosen: {
                          ...chosen,
                          [question.id]: checked ? [...rest, option.label] : rest,
                        },
                      });
                    }}
                  />
                ))}
                {question.isOther && (
                  <Checkbox
                    label="Other"
                    checked={other[question.id] ?? false}
                    onChange={(checked) => {
                      saveDraft({ other: { ...other, [question.id]: checked } });
                    }}
                  />
                )}
              </div>
            )}
            {question.options && !question.multiSelect && (
              <Select
                label={question.header}
                fill
                value={other[question.id] ? "other" : (chosen[question.id]?.[0] ?? "")}
                options={[
                  { value: "", label: "Choose an answer" },
                  ...question.options.map((option) => ({
                    value: option.label,
                    label: option.description
                      ? `${option.label} — ${option.description}`
                      : option.label,
                  })),
                  ...(question.isOther ? [{ value: "other", label: "Other" }] : []),
                ]}
                onChange={(value) => {
                  const writeIn = question.isOther && value === "other";
                  saveDraft({
                    other: { ...other, [question.id]: writeIn },
                    chosen: { ...chosen, [question.id]: writeIn || value === "" ? [] : [value] },
                  });
                }}
              />
            )}
            {(question.options === null || other[question.id]) && (
              <TextInput
                label={question.header}
                type={question.isSecret ? "password" : "text"}
                value={typed[question.id] ?? ""}
                onChange={(value) => {
                  saveDraft({ typed: { ...typed, [question.id]: value } });
                }}
              />
            )}
          </Field>
        ))}
      </div>
      <div className="row approval-actions">
        <Button
          loading={dispatch.isPending}
          variant="solid"
          size="compact"
          type="submit"
          disabled={!ready || dispatch.isPending}
        >
          Send answer
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </form>
  );
}

const CHANGE_MARK = { add: "A", update: "M", delete: "D" } as const;

function StatusMark({ status }: { status: ItemStatus }) {
  switch (status) {
    case "in_progress":
      return <span className="item-status item-status-running">running…</span>;
    case "failed":
      return <span className="item-status item-status-failed">failed</span>;
    case "declined":
      return <span className="item-status item-status-failed">declined</span>;
    case "completed":
      return null;
  }
}

const TranscriptItem = memo(function TranscriptItem({
  item,
  agent,
  live = false,
  openStorageKey,
  onSendReply,
  finishedAt = null,
  startedAt,
}: {
  item: SessionItem;
  onSendReply?: ((text: string) => void) | undefined;
  /** When the turn finished, shown after this answer's actions. */
  finishedAt?: number | null;
  /** When the turn started: the finish time is dated only if it's another day. */
  startedAt?: number;
  agent: string;
  live?: boolean;
  openStorageKey?: string;
}) {
  const [open, setOpen] = useState(
    () => openStorageKey !== undefined && readStored(openStorageKey) === "true",
  );
  const toggle = () => {
    if (openStorageKey !== undefined) writeStored(openStorageKey, String(!open));
    setOpen(!open);
  };
  switch (item.type) {
    case "warning":
      return <Notice tone="warning">{item.text}</Notice>;
    case "acknowledgement":
      // Dingus's quick spoken reaction, before he gets to work.
      return (
        <div className="message message-acknowledgement">
          <Prose text={item.text} />
        </div>
      );
    case "user_message":
      return (
        <div className="message message-user">
          <span className="message-author">{isWakeMessage(item.text) ? "MergeTray" : "You"}</span>
          <div className="prompt-content">
            <Prose text={item.text} />
            <CopyMessage text={item.text} prompt />
          </div>
        </div>
      );
    case "agent_message":
      return (
        <div
          className={[
            "message",
            item.finalAnswer ? "" : "message-commentary",
            live ? "message-streaming" : "",
          ]
            .filter(Boolean)
            .join(" ")}
        >
          <span className="message-author">{agent}</span>
          <Prose text={item.text} muted={!item.finalAnswer} streaming={live} />
          {item.finalAnswer && (
            <ReplyActions
              text={item.text}
              onSendReply={onSendReply}
              finishedAt={finishedAt}
              startedAt={startedAt}
            />
          )}
        </div>
      );
    case "reasoning":
      return <Reasoning summary={item.summary} open={open} onToggle={toggle} />;
    case "command":
      return (
        <div className={`command command-${item.status}`}>
          <button
            type="button"
            className="command-line"
            onClick={toggle}
            aria-expanded={open}
            title={item.cwd === "" ? undefined : `in ${item.cwd}`}
          >
            <ChevronIcon className={open ? "command-chevron open" : "command-chevron"} />
            {item.description === null ? (
              <span className="mono truncate" title={item.command}>
                <span className="command-prompt">$</span> {item.command}
              </span>
            ) : (
              <span className="command-description truncate" title={item.command}>
                {item.description}
              </span>
            )}
            {item.exitCode !== null &&
            item.exitCode !== 0 &&
            (item.status === "completed" || item.status === "failed") ? (
              <span className="item-status item-status-failed">exit {item.exitCode}</span>
            ) : (
              <StatusMark status={item.status} />
            )}
          </button>
          {open && (
            <div className="command-detail">
              {item.description !== null && (
                <pre className="command-text">
                  <span className="command-prompt">$</span> {item.command}
                </pre>
              )}
              {item.output === "" ? (
                <p className="command-empty">No output</p>
              ) : (
                <pre className="command-output">
                  {item.outputTruncated ? "…\n" : ""}
                  {item.output}
                </pre>
              )}
              <div className="command-actions">
                <CopyMessage text={item.command} label="Copy command" />
                {item.output !== "" && <CopyMessage text={item.output} label="Copy output" />}
              </div>
            </div>
          )}
        </div>
      );
    case "file_change":
      return (
        <div className={`file-change file-change-${item.status}`}>
          <span className="file-change-heading">
            {item.status === "completed"
              ? "Changed"
              : item.status === "declined"
                ? "Declined changes to"
                : "Changing"}{" "}
            {item.changes.length === 1 ? "1 file" : `${String(item.changes.length)} files`}
          </span>
          <ul>
            {(open ? item.changes : item.changes.slice(0, 3)).map((change) => (
              <li key={change.path} className="mono">
                <span className={`change-mark change-${change.kind}`}>
                  {CHANGE_MARK[change.kind]}
                </span>{" "}
                <span className="file-change-path" title={change.path}>
                  {splitPath(change.path).name}
                </span>
                <DiffCounts totals={change} />
              </li>
            ))}
          </ul>
          {item.changes.length > 3 && (
            <button
              type="button"
              className="file-change-more"
              aria-expanded={open}
              onClick={toggle}
            >
              {open ? "Less" : `+${String(item.changes.length - 3)} more`}
            </button>
          )}
        </div>
      );
    case "turn_diff":
      return null;
    case "plan":
      return (
        <div className="message message-commentary plan">
          <span className="message-author">Plan</span>
          <p className="prose plan-text">{item.text}</p>
        </div>
      );
    case "tool_image":
      return (
        <MarkdownImage
          image={{ kind: "image", href: item.source, text: "Tool image", external: false }}
        />
      );
    case "tool_call": {
      const tool = describeTool(item.name, item.detail);
      return (
        <div
          className={["tool-call", `tool-call-${item.status}`, tool.quiet ? "tool-call-quiet" : ""]
            .filter(Boolean)
            .join(" ")}
          title={item.name}
        >
          <span className={tool.subject === null ? "tool-verb tool-verb-only" : "tool-verb"}>
            {tool.verb}
          </span>
          {tool.subject !== null && (
            <span
              className={
                item.detail === null ? "tool-detail truncate" : "tool-detail mono truncate"
              }
              title={`${tool.subject}\n${item.name}`}
            >
              {tool.subject}
            </span>
          )}
          {tool.tag !== null && <span className="tool-name">{tool.tag}</span>}
          <StatusMark status={item.status} />
        </div>
      );
    }
    case "web_search":
      return (
        <div className="tool-call">
          <span className="tool-verb">Searched the web</span>
          <span className="tool-detail truncate" title={item.query}>
            “{item.query}”
          </span>
        </div>
      );
  }
});

/** Under an answer: copy it, send it on, and when the turn finished. */
function ReplyActions({
  text,
  onSendReply,
  finishedAt,
  startedAt,
}: {
  text: string;
  onSendReply: ((text: string) => void) | undefined;
  finishedAt: number | null;
  startedAt: number | undefined;
}) {
  return (
    <CopyMessage text={text}>
      {onSendReply && (
        <Button
          variant="ghost"
          size="compact"
          onClick={() => {
            onSendReply(text);
          }}
        >
          Send to session
        </Button>
      )}
      {finishedAt !== null && (
        <TurnTime className="reply-time" at={finishedAt} reference={startedAt ?? finishedAt} />
      )}
    </CopyMessage>
  );
}

/** Reasoning: a few lines by default, the rest on request. */
function Reasoning({
  summary,
  open,
  onToggle,
}: {
  summary: string;
  open: boolean;
  onToggle: () => void;
}) {
  const long = summary.length > 280 || summary.split("\n").length > 4;
  return (
    <div className={long && !open ? "reasoning reasoning-clamped" : "reasoning"}>
      <Prose text={summary} muted />
      {long && (
        <button type="button" className="file-change-more" aria-expanded={open} onClick={onToggle}>
          {open ? "Less" : "More"}
        </button>
      )}
    </div>
  );
}

function CopyMessage({
  text,
  prompt = false,
  label,
  children,
}: {
  text: string;
  children?: ReactNode;
  prompt?: boolean;
  label?: string;
}) {
  const { copy, copied, copying, error } = useCopy(text);
  const title = label ?? (prompt ? "Copy prompt" : "Copy reply");
  return (
    <div className="reply-actions">
      <Button
        variant="ghost"
        size="compact"
        loading={copying}
        title={copied ? "Copied" : title}
        aria-label={copied ? "Copied" : title}
        onClick={() => {
          void copy();
        }}
      >
        <CopyIcon />
        {!prompt && (copied ? "Copied" : (label ?? "Copy"))}
      </Button>
      {children}
      {error && <ErrorNotice error={error} />}
    </div>
  );
}

function SendReplyDialog({
  reply,
  recipients,
  onClose,
}: {
  reply: string;
  recipients: readonly SelectOption[];
  onClose: () => void;
}) {
  const dispatch = useDispatch();
  const [sessionId, setSessionId] = useState(
    recipients.length === 1 ? (recipients[0]?.value ?? "") : "",
  );
  const [instruction, setInstruction] = useState("");
  const canSend =
    !dispatch.isPending &&
    instruction.trim() !== "" &&
    recipients.some((recipient) => recipient.value === sessionId);
  return (
    <Modal
      open
      title="Send to session"
      description="Send this reply with an instruction as a follow-up."
      busy={dispatch.isPending}
      onClose={onClose}
      footer={
        <>
          <Button size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            size="large"
            variant="solid"
            className="button-primary"
            disabled={!canSend}
            loading={dispatch.isPending}
            onClick={() => {
              dispatch.mutate(
                {
                  type: "send_follow_up",
                  sessionId,
                  text: `${instruction.trim()}\n\nReply from another session:\n\n${reply}`,
                  files: [],
                  model: null,
                  effort: null,
                },
                { onSuccess: onClose },
              );
            }}
          >
            Send
          </Button>
        </>
      }
    >
      <Field label="Session">
        <Select
          label="Session"
          options={recipients}
          value={sessionId}
          valueLabel="Choose a session"
          onChange={setSessionId}
          disabled={dispatch.isPending}
          fill
        />
      </Field>
      {recipients.length === 0 && <p>No other session is ready for a follow-up.</p>}
      <label className="flex flex-col gap-1 font-medium">
        Instruction
        <TextArea
          label="Instruction"
          className="font-normal"
          rows={3}
          value={instruction}
          disabled={dispatch.isPending}
          onChange={setInstruction}
        />
      </label>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}

/** The immutable definition selected for this session, for both providers. */
function TaskProvenance({ task }: { task: AgentTask | null }) {
  if ((task?.kind !== "definition" && task?.kind !== "automation_task") || task.snapshot === null)
    return null;
  const { definition, prompt } = task.snapshot;
  return (
    <Disclosure
      title={`${definition.name} · revision ${String(definition.revision)}`}
      variant="boxed"
    >
      <pre>{prompt}</pre>
      {definition.resultSchema !== null && (
        <pre>{JSON.stringify(definition.resultSchema, null, 2)}</pre>
      )}
    </Disclosure>
  );
}
