import type { RepositoryId } from "../bindings/RepositoryId";
import type { Stream } from "../bindings/Stream";
import type { StreamSummary } from "../bindings/StreamSummary";

/** The repository a new stream starts in: the repository of the most recently
 *  created stream, or the sole registered repository when no repository streams
 *  exist yet. */
export function defaultNewStreamRepository(
  summaries: readonly StreamSummary[],
  registered: readonly RepositoryId[],
): RepositoryId | null {
  let latest: { repositoryId: RepositoryId; createdAt: number } | null = null;
  for (const { stream } of summaries) {
    if (stream.repositoryId === null || !registered.includes(stream.repositoryId)) continue;
    if (latest === null || stream.createdAt > latest.createdAt) {
      latest = { repositoryId: stream.repositoryId, createdAt: stream.createdAt };
    }
  }
  return latest?.repositoryId ?? (registered.length === 1 ? (registered[0] ?? null) : null);
}

/** Streams just made blank, whose title takes focus when they first open. */
const awaitingTitle = new Set<string>();

export function focusTitleWhenOpened(streamId: string): void {
  awaitingTitle.add(streamId);
}

/** Whether this stream was just made blank; true once. */
export function takeTitleFocus(streamId: string): boolean {
  return awaitingTitle.delete(streamId);
}

/** Streams made with New stream in this session: leaving one untouched discards it. */
const madeNew = new Set<string>();

/** New streams whose sidebar row hasn't slid in yet. */
const toAppear = new Set<string>();

/** A copy of the streams made this session, replaced whenever they change, so
 *  views that order by them (Attention puts them first) re-sort. */
let snapshot: ReadonlySet<string> = new Set();
const listeners = new Set<() => void>();
function changed() {
  snapshot = new Set(madeNew);
  for (const listener of listeners) listener();
}

/** For `useSyncExternalStore`, with `madeStreams`. */
export function subscribeNew(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function madeStreams(): ReadonlySet<string> {
  return snapshot;
}

export function markNew(streamId: string): void {
  madeNew.add(streamId);
  toAppear.add(streamId);
  changed();
}

/** Whether this new stream's sidebar row should slide in; true once. */
export function takeAppearance(streamId: string): boolean {
  return toAppear.delete(streamId);
}

/** Whether this stream was made with New stream and not yet left. */
export function isNew(streamId: string): boolean {
  return madeNew.has(streamId);
}

/** Whether this stream was made with New stream and not yet left; true once. */
export function takeNew(streamId: string): boolean {
  const left = madeNew.delete(streamId);
  if (left) changed();
  return left;
}

/** What a stream holds, as far as deciding whether anyone has put anything in it. */
interface StreamContents {
  summary: { stream: Pick<Stream, "title" | "intent" | "note" | "pinnedAt"> };
  links: readonly unknown[];
  sessions: readonly unknown[];
  terminals: readonly unknown[];
  descendants: readonly unknown[];
  environment: unknown;
  pullRequest: unknown;
}

/** Nothing in it yet: no title, context, issue, note, worktree, session, terminal, pull request, or sub-stream. */
export function isUntouched(detail: StreamContents): boolean {
  const { stream } = detail.summary;
  return (
    (stream.title.trim() === "" || stream.title === "Untitled stream") &&
    stream.intent.trim() === "" &&
    stream.note === null &&
    stream.pinnedAt === null &&
    detail.links.length === 0 &&
    detail.sessions.length === 0 &&
    detail.terminals.length === 0 &&
    detail.descendants.length === 0 &&
    detail.environment === null &&
    detail.pullRequest === null
  );
}
