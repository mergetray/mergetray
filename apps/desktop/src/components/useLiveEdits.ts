import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { backend } from "../api";
import { streamCodeQuery, useStreamDevice } from "../api/queries";
import type { CodeFile } from "../bindings/CodeFile";
import type { DeviceId } from "../bindings/DeviceId";
import type { SessionSummary } from "../bindings/SessionSummary";
import type { StreamId } from "../bindings/StreamId";
import {
  editsEnded,
  nextChange,
  nextLookDelay,
  pruneEdits,
  worktreeChanged,
  worktreeEdits,
  writesCode,
  writingFinished,
  writingStarted,
  type LiveEdit,
} from "../lib/liveEdits";
import { isActive } from "./SessionView";

/** The ids of the sessions that pass `keep`, as one stable string. */
const sessionIds = (
  sessions: readonly SessionSummary[] | undefined,
  keep: (session: SessionSummary["session"]) => boolean,
) =>
  (sessions ?? [])
    .filter(({ session }) => keep(session))
    .map(({ session }) => session.id)
    .sort()
    .join("\n");

/** One session's live events, for as long as it works. */
interface Attachment {
  token: number | null;
  released: boolean;
}

function release(sessionId: string, attachment: Attachment, deviceId: DeviceId | undefined) {
  attachment.released = true;
  if (attachment.token !== null) {
    void (deviceId === undefined
      ? backend.detachSession(sessionId, attachment.token)
      : backend.detachSession(sessionId, attachment.token, deviceId));
  }
}

const nothing = () => undefined;

/**
 * Code the stream's working sessions are writing, and the moment it was last
 * looked at. While an agent writes code, the worktree is read every couple of
 * seconds (less often while nothing changes), and right away when an agent
 * reports an edit or ends its turn: agents often edit from the shell, which
 * they don't report. `active` says whether any session is working.
 */
export function useLiveEdits(
  streamId: StreamId,
  sessions: readonly SessionSummary[] | undefined,
  enabled = true,
): { edits: LiveEdit[]; now: number; active: boolean } {
  const client = useQueryClient();
  const deviceId = useStreamDevice(streamId);
  const [edits, setEdits] = useState<LiveEdit[]>([]);
  const [now, setNow] = useState(() => Date.now());
  const working = useMemo(
    () => sessionIds(sessions, (session) => isActive(session.state)),
    [sessions],
  );
  // Sessions writing code this moment, not waiting on someone: the worktree
  // is read on a timer only while there are some.
  const busy = useMemo(
    () =>
      sessionIds(sessions, (session) => session.state === "working" && writesCode(session.task)),
    [sessions],
  );
  const active = working !== "";
  const observing = active && enabled;

  // A session that stopped working or detached leaves its in-progress marks behind.
  const observedWorking = observing ? working : "";
  const [watched, setWatched] = useState(observedWorking);
  if (watched !== observedWorking) {
    setWatched(observedWorking);
    const ids = new Set(observedWorking === "" ? [] : observedWorking.split("\n"));
    setEdits((current) => editsEnded(current, ids));
  }

  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  // Reads the worktree now, while sessions work.
  const lookNow = useRef<() => void>(nothing);
  const polling = useRef(busy !== "");
  const observingRef = useRef(observing);
  useEffect(() => {
    observingRef.current = observing;
  }, [observing]);
  // Baseline files and monotonic generation shared across observation cycles so
  // retired polls cannot overwrite newer snapshots and deferred reads keep their baseline.
  const seenRef = useRef<{ streamId: StreamId; files: CodeFile[] | null }>({
    streamId,
    files: null,
  });
  const lookGenRef = useRef(0);
  const pendingLookRef = useRef(false);

  const readWorktree = useCallback(async () => {
    const gen = ++lookGenRef.current;
    const branch = streamCodeQuery(streamId, { type: "branch" }, deviceId);
    const code =
      deviceId === undefined
        ? await backend.streamCode(streamId, { type: "branch" })
        : await backend.streamCode(streamId, { type: "branch" }, deviceId);
    // A look started before the turn ended still counts; unmount, stream switch,
    // or a superseded observation does not.
    if (!mounted.current || gen !== lookGenRef.current) return false;
    const after = code?.files ?? [];
    const previous = seenRef.current.streamId === streamId ? seenRef.current.files : null;
    seenRef.current = { streamId, files: after };
    if (previous === null || !worktreeChanged(previous, after)) return false;
    const at = Date.now();
    setEdits((current) => worktreeEdits(current, previous, after, at));
    setNow(at);
    // The list catches up; changed files show their turn as they type.
    client.setQueryData(branch.queryKey, code);
    return true;
  }, [streamId, deviceId, client]);

  // Reset baseline and invalidate retired polls when observation is disabled or
  // the stream changes; flush any completion-triggered read once visible again.
  useEffect(() => {
    if (!enabled) {
      lookGenRef.current += 1;
      pendingLookRef.current = false;
      seenRef.current = { streamId, files: null };
      return;
    }
    if (seenRef.current.streamId !== streamId) {
      lookGenRef.current += 1;
      pendingLookRef.current = false;
      seenRef.current = { streamId, files: null };
    }
    const onVisibilityChange = () => {
      if (
        typeof document !== "undefined" &&
        !document.hidden &&
        pendingLookRef.current &&
        !observingRef.current
      ) {
        pendingLookRef.current = false;
        void readWorktree().catch(nothing);
      }
    };
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibilityChange);
    }
    return () => {
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibilityChange);
      }
    };
  }, [enabled, streamId, readWorktree]);

  useEffect(() => {
    if (!observing) return;
    // Once the sessions stop, no more looks are scheduled; one already asked
    // for (the turn ending) still happens.
    let stopped = false;
    let looking = false;
    let again = false;
    let delay: number | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const isHidden = () => typeof document !== "undefined" && document.hidden;
    const schedule = (changed: boolean) => {
      clearTimeout(timer);
      delay = nextLookDelay(delay, changed);
      if (!stopped && polling.current && !isHidden()) timer = setTimeout(() => void look(), delay);
    };
    const look = async () => {
      if (looking) {
        again = true;
        return;
      }
      looking = true;
      let changed = false;
      try {
        changed = await readWorktree();
      } catch {
        // No worktree yet, or git is busy: the next look tries again.
      } finally {
        looking = false;
        if (again && mounted.current && !stopped && !isHidden()) {
          again = false;
          void look();
        } else {
          again = false;
          schedule(changed);
        }
      }
    };
    const onVisibilityChange = () => {
      if (isHidden()) {
        clearTimeout(timer);
      } else if (!stopped && (polling.current || pendingLookRef.current)) {
        pendingLookRef.current = false;
        delay = null;
        void look();
      }
    };
    lookNow.current = () => {
      if (isHidden()) {
        pendingLookRef.current = true;
        return;
      }
      pendingLookRef.current = false;
      delay = null;
      void look();
    };
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibilityChange);
    }
    if (!isHidden()) {
      pendingLookRef.current = false;
      void look();
    }
    return () => {
      stopped = true;
      clearTimeout(timer);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibilityChange);
      }
      lookNow.current = nothing;
    };
  }, [observing, readWorktree]);

  // An agent starting to write again reads the worktree right away.
  useEffect(() => {
    const was = polling.current;
    polling.current = busy !== "";
    if (polling.current && !was) lookNow.current();
  }, [busy]);

  // Each working session's events, attached once while it works.
  const attached = useRef(
    new Map<string, { attachment: Attachment; deviceId: DeviceId | undefined }>(),
  );
  useEffect(() => {
    const map = attached.current;
    const ids = new Set(!observing || working === "" ? [] : working.split("\n"));
    for (const [sessionId, entry] of map) {
      if (ids.has(sessionId) && entry.deviceId === deviceId) continue;
      map.delete(sessionId);
      release(sessionId, entry.attachment, entry.deviceId);
    }
    for (const sessionId of ids) {
      if (map.has(sessionId)) continue;
      const attachment: Attachment = { token: null, released: false };
      map.set(sessionId, { attachment, deviceId });
      const onEvent = (event: import("../bindings/SessionEvent").SessionEvent) => {
        if (map.get(sessionId)?.attachment !== attachment) return;
        if (event.type === "item_started" && event.item.type === "file_change") {
          const paths = event.item.changes.map((change) => change.path);
          setEdits((current) => writingStarted(current, sessionId, event.itemId, paths));
        } else if (event.type === "item_completed") {
          const { itemId, item } = event.record;
          if (item.type === "file_change") {
            setEdits((current) => writingFinished(current, itemId));
            lookNow.current();
          } else if (item.type === "turn_diff") lookNow.current();
        }
      };
      void (
        deviceId === undefined
          ? backend.attachSession(sessionId, onEvent)
          : backend.attachSession(sessionId, onEvent, deviceId)
      )
        .then((token) => {
          if (attachment.released) {
            void (deviceId === undefined
              ? backend.detachSession(sessionId, token)
              : backend.detachSession(sessionId, token, deviceId));
          } else {
            attachment.token = token;
          }
        })
        // A session that ended between listing and attaching has nothing to show.
        .catch(nothing);
    }
  }, [observing, working, deviceId]);
  useEffect(() => {
    const map = attached.current;
    return () => {
      for (const [sessionId, entry] of map) release(sessionId, entry.attachment, entry.deviceId);
      map.clear();
    };
  }, []);

  // Redraw when a file starts or stops typing, and drop the ones done.
  useEffect(() => {
    const next = nextChange(edits, now);
    if (next === null) return;
    const timer = setTimeout(
      () => {
        const at = Date.now();
        setEdits((current) => pruneEdits(current, at));
        setNow(at);
      },
      Math.max(0, next - Date.now()),
    );
    return () => {
      clearTimeout(timer);
    };
  }, [edits, now]);

  return { edits, now, active };
}
