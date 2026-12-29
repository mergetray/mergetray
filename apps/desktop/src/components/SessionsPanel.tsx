import { AGENT_OPTIONS, SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { takeNew } from "../lib/newStream";
import { rememberedAgent } from "../lib/agentPreference";
import { useEffect, useLayoutEffect, useRef, useState, type SetStateAction } from "react";
import { startedReviewSession } from "../lib/reviewSession";
import { hasSessionDraft, useSessionDraft } from "./useSessionDraft";

import { apiErrorOf } from "../api";
import {
  useDiagnostics,
  useDispatch,
  useSettings,
  useStreamCode,
  useStreamDeviceContext,
  useStreamKindSaving,
} from "../api/queries";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { RepositoryCommand } from "../bindings/RepositoryCommand";
import type { SessionId } from "../bindings/SessionId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import type { TerminalId } from "../bindings/TerminalId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { readStored, writeStored } from "../lib/storage";
import { ErrorNotice } from "./ErrorNotice";
import { ChevronIcon, PlusIcon, TerminalIcon } from "./Icons";
import { IconButton } from "./IconButton";
import type { SessionChoice } from "./useSessionDraft";
import { rememberApproval, rememberedApproval } from "../lib/approvalPreference";
import { RecreateWorktreeNotice } from "./RecreateWorktreeNotice";
import { isActive, SessionView, useFillRemainingHeight } from "./SessionView";
import { plainText } from "../lib/markdown";
import mergeTrayIcon from "../../src-tauri/icons/icon.png";
import { FirstSessionRepository, repositoryMoveOf } from "./FirstSessionRepository";
import { canChangeRepository, repositoryLabel, waitingOnRepositoryMove } from "../lib/repository";
import { SessionComposer } from "./SessionComposer";
import { markArriving, settle, slideToFooter } from "../lib/sessionLaunch";
import { Select } from "./Select";
import { RadioGroup } from "./RadioGroup";
import { STREAM_KIND_OPTIONS } from "../lib/streamKind";
import { useIssueUnavailable } from "./useIssueUnavailable";
import { SessionPicker, stepPicker, type PickerItem } from "./SessionPicker";
import type { TabsStatusTone } from "./Tabs";
import { TerminalView } from "./TerminalView";
import { Spinner } from "./Spinner";
import { useRepositoryAgentConfigPrompt } from "./RepositoryAgentConfigDialog";

/** Which part of the Sessions tab is showing. */
export type SessionSelection =
  | { kind: "latest" }
  | { kind: "new" }
  | { kind: "opening-terminal" }
  | { kind: "session"; id: SessionId; turnId?: string }
  | { kind: "terminal"; id: TerminalId };

/** A terminal's size until the view measures it. */
const TERMINAL_SIZE = { rows: 24, cols: 100 } as const;

type Dispatch = ReturnType<typeof useDispatch>;

/** Opens a terminal (or runs a repository command in one), showing it once the core reports it. */
export function openTerminal(
  dispatch: Dispatch,
  onSelect: (selected: SessionSelection) => void,
  request:
    | { type: "open_terminal"; streamId: StreamId }
    | { type: "run_repository_command"; streamId: StreamId; command: RepositoryCommand },
) {
  onSelect({ kind: "opening-terminal" });
  // Promise handlers also settle the selection after the initiating view unmounts.
  void dispatch.mutateAsync({ ...request, ...TERMINAL_SIZE }).then(
    (outcome) => {
      if (outcome.type === "terminal_opened")
        onSelect({ kind: "terminal", id: outcome.terminal.id });
    },
    () => {
      onSelect({ kind: "latest" });
    },
  );
}

interface SessionsPanelProps {
  detail: StreamDetail;
  selected: SessionSelection;
  onSelect: (selected: SessionSelection) => void;
  /** Automatic following does not replace the person's remembered selection. */
  onFollow: (selected: SessionSelection) => void;
  onShowComment: (id: string) => void;
  /** The terminal docked under the sessions, or one opening. */
  docked?: DockedTerminal;
  onCloseDocked?: () => void;
  /** Open another terminal in the dock. */
  onNewTerminal?: () => void;
  /** Show another running terminal in the dock. */
  onShowTerminal?: (id: TerminalId) => void;
  /** Opens the Code tab, at a file when given. */
  onShowInCode?: (path?: string) => void;
}

const DOCK_HEIGHT_KEY = "mergetray.terminalDockHeight";
const DOCK_MIN_PX = 120;
const DOCK_MS = 240;
const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
/** Room the sessions keep above a terminal dragged tall. */
const DOCK_ROOM_ABOVE_PX = 160;

/**
 * Fixes the dock's terminal at its current size while the dock's height
 * changes around it in an animation; the dock clips it. Returns the release.
 */
export function holdTerminal(dock: HTMLElement): () => void {
  const body = dock.querySelector<HTMLElement>(".terminal-dock-body");
  if (!body) return () => undefined;
  body.style.height = `${String(body.getBoundingClientRect().height)}px`;
  body.style.flex = "none";
  dock.style.overflow = "hidden";
  return () => {
    body.style.height = "";
    body.style.flex = "";
    dock.style.overflow = "";
  };
}

/** What the terminal dock under the sessions shows, if it's open. */
export type DockedTerminal = { kind: "opening" } | { kind: "terminal"; id: TerminalId } | null;

/** A stream's agent sessions: an ongoing one open, others a click away, and a way to start one. */
export function SessionsPanel({
  detail,
  selected,
  onSelect,
  onFollow,
  onShowComment,
  docked = null,
  onCloseDocked,
  onNewTerminal,
  onShowTerminal,
  onShowInCode,
}: SessionsPanelProps) {
  const code = useStreamCode(detail.summary.stream.id, { type: "branch" });
  const { sessions } = detail;
  // Round ownership must arrive with a new turn, ahead of the throttled Git refresh.
  const turns = sessions.map(({ session }) => session.currentTurnId).join(",");
  const { refetch } = code;
  useEffect(() => {
    void refetch();
  }, [turns, refetch]);
  const dispatch = useDispatch();
  // The dock stays mounted, hidden, after it closes, so showing it again
  // doesn't rebuild the terminal and replay its scrollback.
  const [kept, setKept] = useState<DockedTerminal>(docked);
  if (docked !== null && docked !== kept) setKept(docked);
  const latest =
    (sessions.find(({ session }) => session.endedAt === null) ?? sessions[0])?.session.id ?? null;
  // Resolve "latest" when selected. Background starts must not replace an open composer.
  const [selection, setSelection] = useState({ value: selected, latest });
  if (selection.value !== selected) setSelection({ value: selected, latest });
  // The session showing; null shows the composer (also when there are no sessions yet).
  // Terminals live in the dock below, never up here.
  const open: SessionId | null =
    selected.kind === "session" ? selected.id : selected.kind === "new" ? null : selection.latest;
  const panel = useRef<HTMLDivElement>(null);
  const rounds = code.data?.reviews;
  const previousRounds = useRef<typeof rounds>(undefined);
  useEffect(() => {
    if (rounds === undefined) return;
    const started = startedReviewSession(previousRounds.current, rounds);
    previousRounds.current = rounds;
    if (
      started === null ||
      started === open ||
      selected.kind === "new" ||
      selected.kind === "opening-terminal" ||
      hasSessionDraft(open) ||
      panel.current?.querySelector(".composer")?.contains(document.activeElement)
    )
      return;
    onFollow({ kind: "session", id: started });
  }, [rounds, open, selected.kind, onFollow]);
  const byStart = [...sessions].sort(
    (a, b) => a.session.createdAt - b.session.createdAt || a.session.id.localeCompare(b.session.id),
  );
  const current = byStart.filter(({ session }) => session.endedAt === null);
  const ended = byStart.filter(({ session }) => session.endedAt !== null).reverse();
  // Open sessions keep the order they started in, so one never moves as its state
  // changes; its dot shows the state. Ended ones follow, most recent first.
  const items: PickerItem[] = [
    ...current.map(({ session, pendingApprovals }) => ({
      value: session.id,
      label: plainText(session.title),
      detail: SESSION_PROVIDERS[session.provider].name,
      group: "Open",
      tone: sessionTone(session.state),
      working: session.state === "starting" || session.state === "working",
      pending: pendingApprovals,
    })),
    ...ended.map(({ session }) => ({
      value: session.id,
      label: plainText(session.title),
      detail: SESSION_PROVIDERS[session.provider].name,
      group: "Ended",
      tone: null,
      pending: 0,
    })),
  ];
  const shown = open ?? "new";
  const shownSession = sessions.find(({ session }) => session.id === open)?.session;
  // ‹ › and ⌘⇧[ / ⌘⇧] step through the open sessions, plus an ended one while it's shown;
  // the rest of the ended history stays in the dropdown.
  const stepValues: string[] = current.map(({ session }) => session.id);
  if (shownSession !== undefined && shownSession.endedAt !== null) stepValues.push(shown);
  const show = (value: string) => {
    onSelect(value === "new" ? { kind: "new" } : { kind: "session", id: value });
  };
  // An open session that isn't working can be ended from its row in the menu.
  const endOf = (item: PickerItem) => {
    const target = current.find(({ session }) => session.id === item.value)?.session;
    if (target === undefined || isActive(target.state) || dispatch.isPending) return null;
    return () => {
      if (target.id === open) {
        const index = current.findIndex(({ session }) => session.id === target.id);
        const nearby = current[index + 1] ?? current[index - 1];
        // Move on at once, as closing a tab did, so a slow end never pulls the
        // person away from whatever they open in the meantime.
        onSelect(nearby ? { kind: "session", id: nearby.session.id } : { kind: "new" });
      }
      dispatch.mutate({ type: "end_session", sessionId: target.id });
    };
  };
  // ⌘⇧[ and ⌘⇧] step through the sessions, as the picker's arrows do.
  useGlobalKeydown((event) => {
    if (!event.metaKey || !event.shiftKey || event.ctrlKey || event.altKey) return;
    if (event.code !== "BracketLeft" && event.code !== "BracketRight") return;
    const next = stepPicker(stepValues, shown, event.code === "BracketRight" ? 1 : -1);
    if (next === null) return;
    event.preventDefault();
    show(next);
  });

  return (
    <div className="sessions-panel" ref={panel}>
      {items.length > 0 && (
        <div className="sessions-head">
          <SessionPicker
            value={shown}
            items={items}
            placeholder="New session"
            onChange={show}
            noun="session"
            stepValues={stepValues}
            commands={[{ value: "new", label: "New session" }]}
            endOf={endOf}
          />
          {open !== null && (
            <button
              type="button"
              className="sessions-head-new"
              title="New session"
              onClick={() => {
                onSelect({ kind: "new" });
              }}
            >
              <PlusIcon />
              <span className="sessions-head-new-text">New</span>
            </button>
          )}
        </div>
      )}
      <div className="sessions-body">
        <RecreateWorktreeNotice detail={detail} />
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        {open === null ? (
          <NewSession
            detail={detail}
            onLaunch={() => {
              // Hold the composer while it slides; the new session would otherwise open at once as the latest.
              onSelect({ kind: "new" });
            }}
            onStarted={(id) => {
              onSelect({ kind: "session", id });
            }}
          />
        ) : (
          <SessionView
            key={open}
            sessionId={open}
            sessions={byStart.map(({ session }) => session)}
            reviewCode={code.isPending ? undefined : (code.data ?? null)}
            onShowComment={onShowComment}
            targetTurn={selected.kind === "session" ? selected : undefined}
            onShowInCode={onShowInCode}
            onNewSession={() => {
              onSelect({ kind: "new" });
            }}
          />
        )}
      </div>
      {kept !== null && (
        <TerminalDock
          open={docked !== null}
          terminal={
            kept.kind === "opening"
              ? "opening"
              : (detail.terminals.find((terminal) => terminal.session.id === kept.id) ?? "opening")
          }
          running={detail.terminals
            .filter((terminal) => terminal.running)
            .sort(
              (a, b) =>
                a.session.startedAt - b.session.startedAt ||
                a.session.id.localeCompare(b.session.id),
            )}
          onClose={() => {
            onCloseDocked?.();
          }}
          onNew={() => {
            onNewTerminal?.();
          }}
          onShow={(id) => {
            onShowTerminal?.(id);
          }}
        />
      )}
    </div>
  );
}

/**
 * A terminal docked under the sessions, a third of the panel high, with a
 * header like the Sessions one. Closing it hides it; the terminal keeps
 * running, and Terminal in the footer brings it back.
 */
function TerminalDock({
  open,
  terminal,
  running,
  onClose,
  onNew,
  onShow,
}: {
  /** False while hidden: closed, but kept for showing again. */
  open: boolean;
  terminal: StreamDetail["terminals"][number] | "opening" | null;
  running: StreamDetail["terminals"];
  onClose: () => void;
  onNew: () => void;
  onShow: (id: TerminalId) => void;
}) {
  const end = useDispatch(undefined, { errorNotice: "global" });
  const shown = terminal === "opening" || terminal === null ? null : terminal.session.id;
  const items: PickerItem[] = running.map((item, index) => ({
    value: item.session.id,
    label: `Terminal ${String(index + 1)}`,
    detail: "Running",
    group: "Terminals",
    tone: "active",
    pending: 0,
  }));
  const hasPicker = items.length > 0 || terminal === "opening";
  const dock = useRef<HTMLElement>(null);
  const closing = useRef(false);
  // A closed dock keeps its terminal held until it opens again, so the
  // terminal isn't squeezed and resized on the way out.
  const held = useRef<(() => void) | null>(null);
  // Opens by growing up from the footer, and shrinks away before it closes.
  // Its minimum height is lifted while it moves, and the terminal inside
  // holds its full size, so the shell isn't resized on every frame.
  useLayoutEffect(() => {
    const element = dock.current;
    if (!open || !element) return;
    closing.current = false;
    held.current?.();
    held.current = null;
    for (const animation of element.getAnimations()) animation.cancel();
    // A kept terminal takes the keyboard again, as a new one does.
    element.querySelector<HTMLElement>(".xterm-helper-textarea")?.focus({ preventScroll: true });
    if (reducedMotion()) return;
    const height = element.getBoundingClientRect().height;
    const release = holdTerminal(element);
    const grow = element.animate(
      [
        { height: "0px", minHeight: "0px" },
        { height: `${String(height)}px`, minHeight: "0px" },
      ],
      { duration: DOCK_MS, easing: "cubic-bezier(.2,.8,.2,1)" },
    );
    grow.finished.then(release, release);
    return () => {
      grow.cancel();
    };
  }, [open]);
  const close = () => {
    const element = dock.current;
    if (closing.current) return;
    if (!element || reducedMotion()) {
      onClose();
      return;
    }
    closing.current = true;
    const height = element.getBoundingClientRect().height;
    held.current = holdTerminal(element);
    element
      .animate(
        [
          { height: `${String(height)}px`, minHeight: "0px" },
          { height: "0px", minHeight: "0px" },
        ],
        { duration: DOCK_MS, easing: "cubic-bezier(.4,0,.2,1)", fill: "forwards" },
      )
      .finished.then(onClose, () => undefined);
  };
  // Drag the top edge to resize; the height is remembered. Unset, it's a third of the panel.
  const [height, setHeight] = useState<number | null>(() => {
    const stored = Number(readStored(DOCK_HEIGHT_KEY));
    return Number.isFinite(stored) && stored > 0 ? stored : null;
  });
  const clamp = (value: number, panel: number) =>
    Math.round(Math.min(Math.max(value, DOCK_MIN_PX), panel - DOCK_ROOM_ABOVE_PX));
  const panelHeight = () => dock.current?.parentElement?.getBoundingClientRect().height ?? 600;
  const resize = (next: number) => {
    const value = clamp(next, panelHeight());
    setHeight(value);
    writeStored(DOCK_HEIGHT_KEY, String(value));
  };
  const current = () => dock.current?.getBoundingClientRect().height ?? 0;
  const choose = (value: string) => {
    if (value === "new") onNew();
    else if (value === "end") {
      if (shown === null) return;
      end.mutate({ type: "close_terminal", terminalId: shown });
      const next = running.find((item) => item.session.id !== shown);
      if (next) onShow(next.session.id);
      else close();
    } else onShow(value);
  };
  return (
    <section
      className="terminal-dock"
      aria-label="Terminal"
      ref={dock}
      hidden={!open}
      style={height === null ? undefined : { height: `${String(height)}px` }}
    >
      <div
        className="terminal-dock-resize"
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize the terminal"
        tabIndex={0}
        onPointerDown={(event) => {
          const element = dock.current;
          if (!element) return;
          event.preventDefault();
          // Measured once; while dragging, the dock is sized directly, once a
          // frame, and the height is kept when the drag ends.
          const startY = event.clientY;
          const start = current();
          const panel = panelHeight();
          let next: number | null = null;
          let frame = 0;
          const handle = event.currentTarget;
          handle.setPointerCapture(event.pointerId);
          const move = (moved: PointerEvent) => {
            next = clamp(start + startY - moved.clientY, panel);
            if (frame) return;
            frame = requestAnimationFrame(() => {
              frame = 0;
              if (next !== null) element.style.height = `${String(next)}px`;
            });
          };
          const up = () => {
            handle.removeEventListener("pointermove", move);
            handle.removeEventListener("pointerup", up);
            handle.removeEventListener("pointercancel", up);
            handle.removeEventListener("lostpointercapture", up);
            cancelAnimationFrame(frame);
            if (next === null) return;
            element.style.height = `${String(next)}px`;
            setHeight(next);
            writeStored(DOCK_HEIGHT_KEY, String(next));
          };
          handle.addEventListener("pointermove", move);
          handle.addEventListener("pointerup", up);
          handle.addEventListener("pointercancel", up);
          handle.addEventListener("lostpointercapture", up);
        }}
        onKeyDown={(event) => {
          const step = event.shiftKey ? 48 : 16;
          if (event.key === "ArrowUp") resize(current() + step);
          else if (event.key === "ArrowDown") resize(current() - step);
          else return;
          event.preventDefault();
        }}
        onDoubleClick={() => {
          setHeight(null);
          writeStored(DOCK_HEIGHT_KEY, "");
        }}
      />
      <div className="sessions-head terminal-dock-head">
        <TerminalIcon className="terminal-dock-icon" />
        <span className="sessions-head-label">
          <span className="sessions-head-text">Terminal</span>
        </span>
        {hasPicker && (
          <SessionPicker
            value={terminal === "opening" ? "opening" : (shown ?? "")}
            items={items}
            placeholder={terminal === "opening" ? "Opening terminal…" : "Terminal"}
            onChange={choose}
            noun="terminal"
            commands={[
              { value: "new", label: "New terminal", disabled: terminal === "opening" },
              ...(shown === null ? [] : [{ value: "end", label: "End this terminal" }]),
            ]}
          />
        )}
        <button
          type="button"
          className="sessions-head-new"
          title="New terminal"
          disabled={terminal === "opening"}
          onClick={onNew}
        >
          <PlusIcon />
          <span className="sessions-head-new-text">New</span>
        </button>
        {/* The picker fills the row when there is one; otherwise this keeps Hide on the right. */}
        {!hasPicker && <span className="flex-1" />}
        <IconButton size="compact" label="Hide terminal" title="Hide the terminal" onClick={close}>
          <ChevronIcon style={{ transform: "rotate(90deg)" }} />
        </IconButton>
      </div>
      <div className="terminal-dock-body">
        {terminal === "opening" ? (
          <div className="terminal-dock-note">
            Opening terminal…
            <Spinner size="micro" label="Opening terminal" />
          </div>
        ) : terminal === null ? (
          <p className="terminal-dock-note">This terminal has closed.</p>
        ) : (
          <TerminalView
            terminalId={terminal.session.id}
            streamId={terminal.session.streamId}
            interactive={terminal.running}
          />
        )}
      </div>
    </section>
  );
}

function sessionTone(state: StreamDetail["sessions"][number]["session"]["state"]): TabsStatusTone {
  switch (state) {
    case "starting":
    case "working":
      return "active";
    case "waiting_for_approval":
    case "waiting_for_input":
      return "attention";
    case "idle":
      return "done";
    case "interrupted":
      return "muted";
    case "failed":
      return "danger";
  }
}

export { rememberedAgent } from "../lib/agentPreference";
const choiceKey = (agent: SessionProvider, field: "model" | "effort") =>
  `mergetray.newSession.${agent}.${field}`;

/** An empty stored value means the default: the choice was cleared. */
function storedChoice(key: string): string | null {
  const value = readStored(key);
  return value === "" ? null : value;
}

export function rememberedChoice(agent: SessionProvider): SessionChoice {
  return {
    approvalLevel: rememberedApproval(agent),
    model: storedChoice(choiceKey(agent, "model")),
    effort: storedChoice(choiceKey(agent, "effort")),
  };
}

export function rememberChoice(agent: SessionProvider, choice: SessionChoice) {
  rememberApproval(agent, choice.approvalLevel);
  for (const field of ["model", "effort"] as const) {
    writeStored(choiceKey(agent, field), choice[field] ?? "");
  }
}

/** A new agent terminal's size until the view measures it. */
export const LAUNCH_ROWS = 30;
export const LAUNCH_COLS = 100;

function NewSession({
  detail,
  onLaunch,
  onStarted,
}: {
  detail: StreamDetail;
  onLaunch: () => void;
  onStarted: (id: SessionId) => void;
}) {
  const dispatch = useDispatch();
  // Its own mutation, so starting waits until a repository move has landed.
  const move = useDispatch();
  // Its own mutation too: the Type saves as soon as it's picked.
  const setKind = useDispatch();
  const trust = useRepositoryAgentConfigPrompt();
  const deviceId = useStreamDeviceContext();
  const settings = useSettings(deviceId);
  const tools = useDiagnostics().data?.tools;
  const { stream } = detail.summary;
  const moving = waitingOnRepositoryMove(repositoryMoveOf(move), stream.repositoryId);
  // The core reads the stream's repository and Type when the session starts.
  // Context can change the Type too, so this isn't only `setKind`'s own save.
  const savingKind = useStreamKindSaving(stream.id);
  const holding = moving || savingKind;
  const issueUnavailable = useIssueUnavailable(detail);
  // Issue plans; Delivery starts an ordinary session, which may build.
  const planning = stream.kind === "issue";
  const { isSuccess, reset } = move;
  useEffect(() => {
    // Once detail confirms the move, later changes from Context are independent.
    if (isSuccess && !moving) reset();
  }, [isSuccess, moving, reset]);
  const [draft, updateDraft] = useSessionDraft(`new:${stream.id}`);
  const { draft: prompt, files } = draft;
  const agent = draft.agent ?? settings.data?.defaultAgent ?? rememberedAgent(tools);
  const choice = draft.choice ?? rememberedChoice(agent);
  const windowRef = useRef<HTMLDivElement>(null);
  useFillRemainingHeight(windowRef, true);
  const setAgent = (next: SessionProvider) => {
    updateDraft((current) => ({ ...current, agent: next, choice: rememberedChoice(next) }));
    dispatch.reset();
  };
  const setFiles = (files: SetStateAction<string[]>) => {
    updateDraft((current) => ({
      ...current,
      files: typeof files === "function" ? files(current.files) : files,
    }));
  };
  // Sending fades the heading out and slides the composer down to where the
  // session's own sits; the session takes over once both are done.
  const composerRef = useRef<HTMLDivElement>(null);
  const [launching, setLaunching] = useState(false);
  const [launchKeepRepository, setLaunchKeepRepository] = useState(false);
  const start = () => {
    if (dispatch.isPending || holding || (prompt.trim() === "" && files.length === 0)) return;
    const composer = composerRef.current;
    const panel = windowRef.current;
    takeNew(stream.id);
    setLaunchKeepRepository(canChangeRepository(detail));
    setLaunching(true);
    onLaunch();
    const slid = composer && panel ? slideToFooter(composer, panel) : Promise.resolve();
    const approval =
      choice.approvalLevel === undefined ? {} : { approvalLevel: choice.approvalLevel };
    void dispatch
      .mutateAsync(
        planning
          ? {
              type: "start_planning",
              provider: agent,
              streamId: stream.id,
              prompt,
              files,
              ...approval,
              model: choice.model,
              effort: choice.effort,
            }
          : {
              type: "start_session",
              executionPolicy: { kind: "ordinary" },
              provider: agent,
              streamId: stream.id,
              prompt,
              files,
              ...approval,
              model: choice.model,
              effort: choice.effort,
            },
      )
      .then(async (outcome: ActionOutcome) => {
        await slid;
        if (outcome.type !== "session_started" && outcome.type !== "session_updated") return;
        updateDraft((current) =>
          current === draft ? { draft: "", files: [], choice: null } : current,
        );
        rememberChoice(agent, choice);
        markArriving(outcome.session.id);
        onStarted(outcome.session.id);
      })
      .catch(() => {
        if (composer) settle(composer);
        setLaunching(false);
        setLaunchKeepRepository(false);
      });
  };
  // A title, context or a session: the stream is under way, as readiness sees it.
  const titled = stream.title.trim() !== "" && stream.title !== "Untitled stream";
  const kindChosen = titled || stream.intent.trim() !== "" || detail.sessions.length > 0;
  // The first message sits in the middle of the panel, under what it starts.
  return (
    <div className="session session-conversation" ref={windowRef}>
      {trust.dialog}
      <div className="session-start">
        <div
          className={
            launching ? "session-start-card session-start-launching" : "session-start-card"
          }
        >
          <img className="session-start-mark" src={mergeTrayIcon} alt="" />
          {canChangeRepository(detail) || (launching && launchKeepRepository) ? (
            <FirstSessionRepository
              detail={detail}
              dispatch={move}
              launching={launching && launchKeepRepository}
            />
          ) : (
            <h2 className="session-start-title">
              {detail.sessions.length === 0 ? "Start a session" : "New session"}
            </h2>
          )}
          {/* Choosing what the stream is comes first. Once it has context or a
              session, the composer just plans or builds, and Type in the
              context header changes it. */}
          <div
            className="session-start-kind-collapse"
            data-collapsed={kindChosen ? "true" : "false"}
            inert={kindChosen}
          >
            <div>
              <RadioGroup
                label="Type"
                variant="cards"
                className="session-start-kind"
                value={stream.kind}
                disabled={launching || dispatch.isPending || savingKind}
                options={STREAM_KIND_OPTIONS.map((option) =>
                  option.value === "issue" && issueUnavailable !== null
                    ? { ...option, description: issueUnavailable, disabled: true }
                    : option,
                )}
                onChange={(kind) => {
                  setKind.mutate({ type: "set_stream_kind", streamId: stream.id, kind });
                }}
              />
            </div>
          </div>
          {setKind.isError && <ErrorNotice error={apiErrorOf(setKind.error)} />}
          {move.isError && (
            <div className="session-start-question-error">
              <ErrorNotice
                error={apiErrorOf(move.error)}
                action={{
                  label: detail.repository
                    ? `Keep ${repositoryLabel(detail.repository.repository)}`
                    : "Continue without a repository",
                  onClick: move.reset,
                }}
              />
            </div>
          )}
          <div className="session-start-composer" ref={composerRef}>
            {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
            <SessionComposer
              streamId={stream.id}
              provider={agent}
              text={prompt}
              onTextChange={(text) => {
                updateDraft((current) => ({ ...current, draft: text }));
              }}
              files={files}
              setFiles={setFiles}
              choice={choice}
              onChoiceChange={(choice) => {
                updateDraft((current) => ({ ...current, choice }));
              }}
              onSubmit={() => {
                if (prompt.trim() !== "" || files.length > 0) {
                  trust.request(detail.repository, agent, start);
                }
              }}
              placeholder={
                planning ? "Describe the issue or what to plan…" : "Describe what to work on…"
              }
              label="Prompt"
              action={planning ? "Start planning" : "Start session"}
              disabled={dispatch.isPending || holding}
              submitting={dispatch.isPending}
              allowDefault
              autoFocus
              toolbar={
                <div className="agent-picker">
                  <Select
                    label="Agent"
                    value={agent}
                    options={AGENT_OPTIONS}
                    onChange={(next) => {
                      const provider = AGENT_OPTIONS.find(({ value }) => value === next)?.value;
                      if (provider !== undefined) setAgent(provider);
                    }}
                  />
                </div>
              }
            />
          </div>
        </div>
      </div>
    </div>
  );
}
