import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { useQueryClient } from "@tanstack/react-query";
import { onCodeFileRequest, takeCodeFile } from "../lib/codeFocus";
import { allComments } from "../lib/reviewReplies";

import { apiErrorOf } from "../api";
import {
  GIT_REFRESH_MS,
  streamCodeQuery,
  useStreamCode,
  useDispatch,
  useEnvironmentInspection,
} from "../api/queries";
import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";
import type { CodeScope } from "../bindings/CodeScope";
import type { CodeStaging } from "../bindings/CodeStaging";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { SessionId } from "../bindings/SessionId";
import { diffChunks, fileContents, foldedRows, hasContents, type DiffItem } from "../lib/diffRows";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import {
  hasConflictOrMerge,
  liveFiles,
  phaseOf,
  typedLines,
  type LiveEdit,
} from "../lib/liveEdits";
import { highlightCode } from "../lib/codeHighlight";
import { absoluteDate, relativeTime } from "../lib/format";
import { commentChipLabel } from "../lib/commentChip";
import { plainText } from "../lib/markdown";
import { readStored, writeStored } from "../lib/storage";
import { Button } from "./Button";
import { CopyButton } from "./CopyButton";
import { CheckIcon, ChevronIcon, ExpandAllLinesIcon, ExpandLinesIcon } from "./Icons";
import { IconButton } from "./IconButton";
import { ErrorNotice } from "./ErrorNotice";
import { Spinner } from "./Spinner";
import { CheckoutPullRequest, uncheckedPullRequest } from "./CheckoutPullRequest";
import { Modal } from "./Modal";
import type { TypedRow } from "../lib/typedDiff";
import { useCardMotion, useHandEdits, useTypedRows } from "./useHandEdits";
import { useFindingNavigation, type FindingTarget } from "./useFindingNavigation";
import { CommitDialog } from "./CommitDialog";
import { UpdatePullRequestDialog } from "./UpdatePullRequestDialog";
import type { NextStep } from "../bindings/NextStep";
import type { Action } from "../bindings/Action";

import {
  CommentStream,
  CommentAgents,
  OpenCommentSession,
  CommentComposer,
  CommentThread,
  type CommentDraft,
} from "./ReviewComments";
import type { CodeComment } from "../bindings/CodeComment";
import { ExplodedModule } from "./ExplodedModule";
import { windowOf } from "../lib/realms";

/**
 * The Code tab's solid button: readiness's lead step, when it's one this tab
 * does (posting review replies, or updating the pull request, which posts them
 * after the push). Any other step has no button here.
 */
function branchStep(detail: StreamDetail):
  | {
      kind: "post";
      name: string;
      action: Extract<Action, { type: "sync_review_comments_to_github" }>;
      unavailable: string | null;
    }
  | { kind: "update"; unavailable: string | null }
  | null {
  const { readiness } = detail.summary;
  if (readiness.fromStream !== null) return null;
  const lead: NextStep | undefined = readiness.actions[0];
  if (!lead?.primary) return null;
  const { action, unavailable } = lead;
  if (action.kind === "update_pull_request") return { kind: "update", unavailable };
  if (action.kind === "run_action" && action.action.type === "sync_review_comments_to_github")
    return { kind: "post", name: action.name, action: action.action, unavailable };
  return null;
}

/** Commits shown before folding the older ones away. */
const HISTORY_SHOWN = 6;

/**
 * The Code tab: a head naming the scope, a History of the branch (all changes,
 * what's uncommitted, each commit, the base) to pick it from, and a card per
 * changed file.
 */
export function StreamCodeTab({
  detail,
  onOpenSession,
  focusComment = null,
  live = NOT_WRITING,
  demotePrimary = false,
}: {
  detail: StreamDetail;
  /** Shows a session in the Sessions panel. */
  onOpenSession: (id: SessionId, turnId?: string) => void;
  focusComment?: FindingTarget | null;
  /** Code agents are writing right now (`useLiveEdits`). */
  live?: { edits: LiveEdit[]; now: number };
  demotePrimary?: boolean;
}) {
  const streamId = detail.summary.stream.id;
  const agents = useMemo(
    () => new Map(detail.sessions.map(({ session }) => [session.id, session.provider])),
    [detail.sessions],
  );
  const [scope, setScope] = useState<CodeScope>({ type: "branch" });
  const code = useStreamCode(streamId, scope);
  const branch = useStreamCode(streamId, { type: "branch" });
  const [onlyComments, setOnlyComments] = useState(false);
  const pickScope = useCallback((next: CodeScope) => {
    setOnlyComments(false);
    setScope(next);
  }, []);
  const showBranch = useCallback(() => {
    setScope((current) => (current.type === "branch" ? current : { type: "branch" }));
  }, []);
  const {
    root: codeRoot,
    target,
    opened,
    collapse,
    following,
    latest,
    stop,
    resume,
  } = useFindingNavigation(
    branch.isPlaceholderData ? null : (branch.data ?? null),
    focusComment,
    code.isPlaceholderData ? null : (code.data ?? null),
    showBranch,
  );
  const [clearing, setClearing] = useState(false);
  const clear = useDispatch();
  const syncGithub = useDispatch();
  const [foldRequest, setFoldRequest] = useState<FileFoldRequest | null>(null);
  const foldFiles = (paths: string[], open: boolean) => {
    for (const path of paths) {
      if (!open) collapse(path);
      writeStored(`mergetray.diffCollapsed.${JSON.stringify([streamId, path])}`, String(!open));
    }
    setFoldRequest({ paths, open });
  };
  const [committing, setCommitting] = useState<boolean | null>(null);
  const [updatingPr, setUpdatingPr] = useState(false);
  const staging = useDispatch();
  const stageFiles = staging.mutate;
  const move = useCallback(
    (paths: string[], stage: boolean) => {
      stageFiles({ type: stage ? "stage_files" : "unstage_files", streamId, paths });
    },
    [stageFiles, streamId],
  );
  // The file list belongs to the lens its data came from: while the next
  // lens loads, the last one stays, dimmed, instead of remounting twice.
  const [listScope, setListScope] = useState(scope);
  if (!code.isPlaceholderData && listScope !== scope) setListScope(scope);
  const hand = useHandEdits(
    streamId,
    JSON.stringify([streamId, listScope]),
    code.data?.files ?? NO_FILES,
  );
  const queryClient = useQueryClient();
  // Hovering a lens reads it ahead, so picking it is instant.
  const preview = (next: CodeScope) => {
    queryClient
      .query({ ...streamCodeQuery(streamId, next), staleTime: GIT_REFRESH_MS })
      // Picking the lens shows any error; reading ahead stays quiet.
      .catch(() => undefined);
  };
  // A file asked for from elsewhere (a session's files, a Source link): open
  // its card and glide to it once it's drawn. Those files are the branch's,
  // so the request shows the branch lens. The card is looked up in this
  // tab's own page, which is another window's when Code is undocked.
  const loaded = code.data?.files;
  const [focusRequest, setFocusRequest] = useState(0);
  useEffect(
    () =>
      onCodeFileRequest((asked) => {
        if (asked !== streamId) return;
        setScope({ type: "branch" });
        setFocusRequest((count) => count + 1);
      }),
    [streamId],
  );
  useEffect(() => {
    const container = codeRoot.current;
    if (loaded === undefined || container === null) return;
    const path = takeCodeFile(
      streamId,
      (wanted) =>
        loaded.some((file) => file.path === wanted) && fileCard(container, wanted) !== null,
    );
    if (path === null) return;
    glideToFile(container, path);
  }, [loaded, focusRequest, streamId, codeRoot]);
  if (code.isPending)
    return (
      <div className="stream-code">
        <Spinner label="Loading changes" />
      </div>
    );
  if (code.isError)
    return (
      <div className="stream-code">
        <ErrorNotice error={apiErrorOf(code.error)} />
        <Button
          loading={code.isFetching}
          onClick={() => {
            void code.refetch();
          }}
        >
          Retry
        </Button>
      </div>
    );
  const data = code.data;
  if (data === null)
    return (
      <div className="stream-tab-fill">
        <strong className="sr-only">No changes yet</strong>
        {uncheckedPullRequest(detail) === null ? (
          <ExplodedModule variant="code" label="No changes yet" fill>
            <p>Changes appear here once this stream has a worktree.</p>
          </ExplodedModule>
        ) : (
          <>
            <ExplodedModule variant="code" label="No changes yet" fill />
            <div className="stream-tab-empty">
              <p>Check out the pull request to see its code and work on it.</p>
              <CheckoutPullRequest detail={detail} primary={!demotePrimary} />
            </div>
          </>
        )}
      </div>
    );
  const listed = onlyComments ? data.files.filter((file) => file.comments.length > 0) : data.files;
  // While agents write code, the branch's files show as they're written:
  // each changed file types out in its own card, when its turn comes.
  // Pause live typing during git merges, rebases, or unresolved conflicts.
  const writing = listScope.type === "branch" && !onlyComments && !hasConflictOrMerge(data);
  const rows = writing
    ? liveFiles(listed, live.edits, live.now)
    : listed.map((file) => ({ file, live: null }));
  const files = rows.map((row) => row.file);
  // A file whose last change was just undone stays until it has closed.
  const cards: { file: CodeFile; live: LiveEdit | null; leaving?: boolean }[] = [...rows];
  if (!onlyComments)
    for (const { file, at } of hand.leaving)
      cards.splice(at, 0, { file, live: null, leaving: true });
  const additions = files.reduce((n, file) => n + file.additions, 0);
  const deletions = files.reduce((n, file) => n + file.deletions, 0);
  const included = files.filter((file) => !data.excludedPaths.includes(file.path));
  const comments = allComments(data);
  const step = branchStep(detail);
  const hasLocalComments =
    data.reviews.some((review) => review.commentsClearedAt === null) ||
    comments.some((c) => c.github === null);
  return (
    <CommentStream key={streamId} streamId={streamId}>
      <OpenCommentSession.Provider value={onOpenSession}>
        <CommentAgents.Provider value={agents}>
          <div
            className="stream-code"
            ref={codeRoot}
            onWheelCapture={stop}
            onPointerDownCapture={(event) => {
              if (event.button === 0) stop();
            }}
            onKeyDownCapture={stop}
          >
            <header className="code-head">
              <div className="code-head-title">
                <LensMenu
                  data={data}
                  scope={scope}
                  onScope={pickScope}
                  onPreview={preview}
                  onlyComments={onlyComments}
                  onComments={() => {
                    setOnlyComments(true);
                    showBranch();
                  }}
                />
                <span className="code-head-counts">
                  {plural(files.length, "file")} ·{" "}
                  <Counts additions={additions} deletions={deletions} />
                  {data.openComments > 0 && <> · {plural(data.openComments, "open comment")}</>}
                </span>
                {data.excludedPaths.length > 0 && (
                  <span className="code-head-counts">
                    <Counts
                      additions={included.reduce((n, file) => n + file.additions, 0)}
                      deletions={included.reduce((n, file) => n + file.deletions, 0)}
                    />{" "}
                    after filters
                  </span>
                )}
                <Button
                  size="compact"
                  variant="ghost"
                  disabled={data.excludedPaths.length === 0 || code.isPlaceholderData}
                  onClick={() => {
                    foldFiles(data.excludedPaths, false);
                  }}
                >
                  Auto collapse
                </Button>
                {data.files.length > 0 && (
                  <>
                    <Button
                      size="compact"
                      variant="ghost"
                      disabled={code.isPlaceholderData}
                      onClick={() => {
                        foldFiles(
                          data.files.map((file) => file.path),
                          true,
                        );
                      }}
                    >
                      Expand all files
                    </Button>
                    <Button
                      size="compact"
                      variant="ghost"
                      disabled={code.isPlaceholderData}
                      onClick={() => {
                        foldFiles(
                          data.files.map((file) => file.path),
                          false,
                        );
                      }}
                    >
                      Collapse all files
                    </Button>
                  </>
                )}
                {step?.kind === "post" && (
                  <Button
                    size="compact"
                    variant="solid"
                    loading={syncGithub.isPending}
                    disabled={
                      syncGithub.isPending || code.isPlaceholderData || step.unavailable !== null
                    }
                    {...(step.unavailable === null ? {} : { title: step.unavailable })}
                    onClick={() => {
                      syncGithub.mutate(step.action, {});
                    }}
                  >
                    {syncGithub.isPending ? "Posting…" : step.name}
                  </Button>
                )}
                {step?.kind === "update" && (
                  <Button
                    size="compact"
                    variant="solid"
                    disabled={code.isPlaceholderData || step.unavailable !== null}
                    {...(step.unavailable === null ? {} : { title: step.unavailable })}
                    onClick={() => {
                      setUpdatingPr(true);
                    }}
                  >
                    Update PR
                  </Button>
                )}
                {hasLocalComments && (
                  <Button
                    size="compact"
                    variant="ghost"
                    disabled={
                      code.isPlaceholderData ||
                      data.reviews.some((review) => review.status === "running")
                    }
                    onClick={() => {
                      setClearing(true);
                    }}
                  >
                    Clear comments…
                  </Button>
                )}
              </div>
              <p className="code-head-meta">
                {code.isPlaceholderData && <Spinner size="micro" label="Loading changes" />}
                <BranchLine detail={detail} data={data} />
              </p>
            </header>
            {clearing && (
              <Modal
                open
                title="Clear local comments?"
                description="Delete local threads and replies. Keep round history and snapshots; require a fresh review."
                busy={clear.isPending}
                onClose={() => {
                  setClearing(false);
                }}
                footer={
                  <>
                    <Button
                      disabled={clear.isPending}
                      onClick={() => {
                        setClearing(false);
                      }}
                    >
                      Cancel
                    </Button>
                    <Button
                      variant="solid"
                      className="button-primary"
                      loading={clear.isPending}
                      disabled={clear.isPending}
                      onClick={() => {
                        clear.mutate(
                          { type: "clear_review_comments", streamId },
                          {
                            onSuccess: () => {
                              setClearing(false);
                            },
                          },
                        );
                      }}
                    >
                      Clear comments
                    </Button>
                  </>
                }
              >
                {clear.isError && <ErrorNotice error={apiErrorOf(clear.error)} />}
              </Modal>
            )}
            <LensCard
              data={data}
              scope={scope}
              onScope={pickScope}
              onOpenSession={onOpenSession}
              onCommit={setCommitting}
              onStage={move}
              busy={staging.isPending || code.isPlaceholderData}
            />
            {staging.isError && <ErrorNotice error={apiErrorOf(staging.error)} />}
            {syncGithub.isError && <ErrorNotice error={apiErrorOf(syncGithub.error)} />}
            {updatingPr && (
              <UpdatePullRequestDialog
                detail={detail}
                onClose={() => {
                  setUpdatingPr(false);
                }}
              />
            )}
            {committing !== null && (
              <CommitDialog
                detail={detail}
                staged={committing}
                onClose={() => {
                  setCommitting(null);
                }}
              />
            )}
            {cards.length === 0 ? (
              <p className="code-empty">
                {onlyComments
                  ? "No comments on this branch’s changes."
                  : scope.type === "uncommitted" && data.uncommittedFiles > 0
                    ? "Staged and unstaged changes cancel out against HEAD."
                    : writing && live.edits.length > 0
                      ? "An agent is writing changes."
                      : EMPTY[scope.type]}
              </p>
            ) : (
              <div
                className={code.isPlaceholderData ? "code-files code-files-stale" : "code-files"}
                aria-busy={code.isPlaceholderData}
                key={JSON.stringify(listScope)}
              >
                {cards.map(({ file, live: edit, leaving = false }) => (
                  <FileDiff
                    key={file.path}
                    edits={hand.typed.get(file.path) ?? 0}
                    entering={hand.entering.has(file.path)}
                    leaving={leaving}
                    onSettled={hand.settled}
                    streamId={streamId}
                    file={file}
                    live={edit}
                    now={edit === null ? 0 : live.now}
                    findingTarget={target}
                    onCollapse={collapse}
                    arrival={opened.get(file.path) ?? null}
                    foldRequest={foldRequest}
                    stage={
                      listScope.type === "unstaged"
                        ? true
                        : listScope.type === "staged"
                          ? false
                          : null
                    }
                    // A turn's diff keeps only a few lines around each change.
                    copyable={listScope.type !== "last_turn"}
                    busy={staging.isPending || code.isPlaceholderData}
                    onStage={move}
                  />
                ))}
              </div>
            )}
            {data.unlistedComments.length > 0 && (
              <section aria-label="Comments outside this lens">
                <p className="code-head-meta">Comments outside this lens</p>
                {[...new Set(data.unlistedComments.map((c) => c.path))].map((path) => (
                  <section className="dfile" key={path}>
                    <p className="dfile-path">{path}</p>
                    <div className="outdated-comments">
                      {data.unlistedComments
                        .filter((c) => c.path === path)
                        .map((c) => (
                          <CommentThread key={c.id} comment={c} />
                        ))}
                    </div>
                  </section>
                ))}
              </section>
            )}
            {!following && latest && (
              <div className="code-latest">
                <Button variant="outline" size="compact" onClick={resume}>
                  Latest finding ↓
                </Button>
              </div>
            )}
          </div>
        </CommentAgents.Provider>
      </OpenCommentSession.Provider>
    </CommentStream>
  );
}

const NOT_WRITING = { edits: [], now: 0 };
const NO_FILES: readonly CodeFile[] = [];

/** What each lens says when it has nothing to show. */
const EMPTY: Record<CodeScope["type"], string> = {
  branch: "No changes on this branch yet.",
  uncommitted: "Everything is committed.",
  unstaged: "Nothing unstaged.",
  staged: "Nothing staged.",
  committed: "Nothing committed yet.",
  commit: "No changes in this commit.",
  last_turn: "No changes from the last turn.",
};

/** The lenses in the menu, by kind, in order. A null is a divider. */
type LensType = Exclude<CodeScope["type"], "commit"> | "comments";
const LENSES: ({ type: LensType; label: string } | null)[] = [
  { type: "last_turn", label: "Last Turn" },
  { type: "comments", label: "Comments" },
  null,
  { type: "uncommitted", label: "Uncommitted" },
  { type: "unstaged", label: "Unstaged" },
  { type: "staged", label: "Staged" },
  null,
  { type: "committed", label: "Committed" },
  { type: "branch", label: "Branch" },
];

/**
 * The lens the diff is seen through, as a large select: the model's last
 * turn, git's uncommitted, unstaged and staged changes, what's committed, or
 * the whole branch against its base. One commit is picked from History.
 */
function LensMenu({
  data,
  scope,
  onScope,
  onPreview,
  onlyComments,
  onComments,
}: {
  data: StreamCode;
  scope: CodeScope;
  onScope: (scope: CodeScope) => void;
  onlyComments: boolean;
  onComments: () => void;
  /** A lens the pointer or focus is on, to read ahead. */
  onPreview: (scope: CodeScope) => void;
}) {
  const [open, setOpen] = useState(false);
  // One commit is picked from History; in the menu it sits under Committed.
  const current = onlyComments ? "comments" : scope.type === "commit" ? "committed" : scope.type;
  const commit =
    scope.type === "commit" ? data.commits.find((c) => c.sha === scope.sha) : undefined;
  const label = onlyComments
    ? "Comments"
    : (commit?.title ?? LENSES.find((lens) => lens?.type === scope.type)?.label ?? "Branch");
  const pick = (next: CodeScope) => {
    onScope(next);
    setOpen(false);
  };
  return (
    <div
      className="lens"
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") setOpen(false);
      }}
    >
      <button
        type="button"
        className="lens-trigger"
        aria-haspopup="menu"
        aria-expanded={open}
        title="Show changes by"
        onClick={() => {
          setOpen(!open);
        }}
      >
        <span className="lens-label">{label}</span>
        <ChevronIcon className="lens-chevron" />
      </button>
      {open && (
        <div className="lens-menu" role="menu" aria-label="Show changes by">
          {LENSES.map((item, index) =>
            item === null ? (
              <div key={index} className="lens-divider" role="separator" />
            ) : (
              <div key={item.type} className="lens-row">
                <button
                  type="button"
                  role="menuitemradio"
                  aria-checked={current === item.type}
                  className="lens-item"
                  onPointerEnter={() => {
                    onPreview({ type: item.type === "comments" ? "branch" : item.type });
                  }}
                  onFocus={() => {
                    onPreview({ type: item.type === "comments" ? "branch" : item.type });
                  }}
                  onClick={() => {
                    if (item.type === "comments") {
                      onComments();
                      setOpen(false);
                    } else pick({ type: item.type });
                  }}
                >
                  <span>{item.label}</span>
                  {current === item.type && <CheckIcon className="lens-check" />}
                </button>
              </div>
            ),
          )}
        </div>
      )}
    </div>
  );
}

const plural = (n: number, word: string) => `${String(n)} ${word}${n === 1 ? "" : "s"}`;
const baseName = (data: StreamCode) => data.baseBranch.replace(/^origin\//, "");

/** Where the work stands: branch onto base, commits, what's uncommitted, and the pull request. */
function BranchLine({ detail, data }: { detail: StreamDetail; data: StreamCode }) {
  const pullRequest = detail.pullRequest?.snapshot;
  const unpushed = useEnvironmentInspection(detail.summary.stream.id, true).data?.unpushedCommits;
  return (
    <>
      {data.merged === null ? (
        <>
          <span className="code-branch">{data.branch ?? "detached HEAD"}</span> →{" "}
          <span className="code-branch">{baseName(data)}</span>
          {" · "}
          {data.commits.length === 0
            ? "no commits yet"
            : `${plural(data.commits.length, "commit")} ahead`}
        </>
      ) : (
        <>
          Merged into <span className="code-branch">{data.merged.into}</span>
          {data.merged.commit !== null && (
            <>
              {" "}
              as <code>{data.merged.commit.slice(0, 7)}</code>
            </>
          )}
          {" · "}
          {plural(data.commits.length, "commit")}
        </>
      )}
      {data.uncommittedFiles > 0 && (
        <>
          {" · "}
          <span className="code-uncommitted">
            {data.uncommittedFiles} uncommitted {data.uncommittedFiles === 1 ? "file" : "files"}
          </span>
        </>
      )}
      {unpushed !== undefined && unpushed !== null && unpushed > 0 && (
        <>
          {" · "}
          <span className="code-unpushed">{unpushed} not pushed</span>
        </>
      )}
      {/* The website's demo doesn't mention a pull request it hasn't got, and
          a repository without a GitHub remote can't have one. */}
      {!(
        pullRequest === undefined &&
        (WEBSITE_DEMO || detail.repository?.repository.repo === null)
      ) && (
        <>
          {" · "}
          {pullRequest === undefined
            ? "no pull request yet"
            : `pull request #${String(pullRequest.number)} ${pullRequest.state.toLowerCase()}`}
        </>
      )}
    </>
  );
}

/**
 * The card under the head, explaining the lens you're looking through: the
 * branch's History, one commit, the working tree, what's staged or not, or
 * the turn the changes came from.
 */
function LensCard({
  data,
  scope,
  onScope,
  onCommit,
  onOpenSession,
  onStage,
  busy,
}: {
  data: StreamCode;
  scope: CodeScope;
  onScope: (scope: CodeScope) => void;
  onCommit: (staged: boolean) => void;
  onOpenSession: (id: SessionId) => void;
  /** Stage (or unstage) these files. */
  onStage: (paths: string[], stage: boolean) => void;
  busy: boolean;
}) {
  const all = data.files.map((file) => file.path);
  switch (scope.type) {
    case "branch":
    case "committed":
      return (
        <History
          data={data}
          withUncommitted={scope.type === "branch"}
          onScope={onScope}
          onCommit={() => {
            onCommit(false);
          }}
        />
      );
    case "commit":
      return <CommitCard data={data} sha={scope.sha} onScope={onScope} />;
    case "uncommitted":
      return (
        <section className="hx" aria-label="Working tree">
          <div className="hx-h">
            <b>Working tree</b>
            <span>{plural(data.uncommittedFiles, "uncommitted file")}</span>
            <span className="hx-h-fill" />
            {data.uncommittedFiles > 0 && (
              <Button
                variant="outline"
                size="compact"
                onClick={() => {
                  onCommit(false);
                }}
              >
                Commit
              </Button>
            )}
          </div>
          <div className="lens-rows">
            <button
              type="button"
              className="lens-card-row"
              onClick={() => {
                onScope({ type: "staged" });
              }}
            >
              <span className="lens-card-key">Staged</span>
              <span>{plural(data.stagedFiles, "file")}</span>
              <ChevronIcon className="lens-card-go" />
            </button>
            <button
              type="button"
              className="lens-card-row"
              onClick={() => {
                onScope({ type: "unstaged" });
              }}
            >
              <span className="lens-card-key">Unstaged</span>
              <span>
                {plural(data.unstagedFiles, "file")}
                {data.untrackedFiles > 0 && ` · ${String(data.untrackedFiles)} new`}
              </span>
              <ChevronIcon className="lens-card-go" />
            </button>
          </div>
        </section>
      );
    case "staged":
      return (
        <section className="hx" aria-label="Staged">
          <div className="hx-h">
            <b>Staged</b>
            <span>
              {data.stagedFiles === 0
                ? "Nothing staged"
                : `${plural(data.stagedFiles, "file")} staged · ready to commit`}
            </span>
            <span className="hx-h-fill" />
            {data.stagedFiles > 0 && (
              <Button
                loading={busy}
                variant="ghost"
                size="compact"
                disabled={busy}
                onClick={() => {
                  onStage(all, false);
                }}
              >
                Unstage all
              </Button>
            )}
            {data.stagedFiles > 0 && (
              <Button
                variant="outline"
                size="compact"
                onClick={() => {
                  onCommit(true);
                }}
              >
                Commit
              </Button>
            )}
          </div>
        </section>
      );
    case "unstaged":
      return (
        <section className="hx" aria-label="Unstaged">
          <div className="hx-h">
            <b>Unstaged</b>
            <span>
              {data.unstagedFiles === 0
                ? "Nothing unstaged"
                : `${plural(data.unstagedFiles, "file")} changed but not staged`}
              {data.untrackedFiles > 0 && ` · ${String(data.untrackedFiles)} new, not tracked yet`}
            </span>
            <span className="hx-h-fill" />
            {data.unstagedFiles > 0 && (
              <Button
                loading={busy}
                variant="outline"
                size="compact"
                disabled={busy}
                onClick={() => {
                  onStage(all, true);
                }}
              >
                Stage all
              </Button>
            )}
          </div>
        </section>
      );
    case "last_turn":
      return <TurnCard data={data} onOpenSession={onOpenSession} />;
  }
}

/** The branch as a timeline: what's uncommitted (on Branch), each commit newest first, then the base. */
function History({
  data,
  withUncommitted,
  onCommit,
  onScope,
}: {
  data: StreamCode;
  withUncommitted: boolean;
  onCommit: () => void;
  onScope: (scope: CodeScope) => void;
}) {
  const [showAll, setShowAll] = useState(false);
  // Older commits fold away.
  const shown = showAll ? data.commits : data.commits.slice(0, HISTORY_SHOWN);
  const folded = data.commits.length - shown.length;
  return (
    <section className="hx" aria-label="History">
      <div className="hx-h">
        <b>History</b>
        <span className="code-branch">{data.branch ?? "detached HEAD"}</span>
        <span className="hx-h-fill" />
        <span>{plural(data.commits.length, "commit")}</span>
        {withUncommitted && data.uncommittedFiles > 0 && (
          <Button variant="outline" size="compact" onClick={onCommit}>
            Commit
          </Button>
        )}
      </div>
      <ol className="hx-list">
        {withUncommitted && (
          <HistoryRow
            kind="wip"
            away={data.uncommittedFiles === 0}
            selected={false}
            onSelect={() => {
              onScope({ type: "uncommitted" });
            }}
            label={<span className="hx-t">Uncommitted changes</span>}
            meta={plural(data.uncommittedFiles, "file")}
          />
        )}
        {shown.map((commit) => (
          <HistoryRow
            key={commit.sha}
            kind="commit"
            selected={false}
            onSelect={() => {
              onScope({ type: "commit", sha: commit.sha });
            }}
            label={
              <>
                <span className="hx-sha">{commit.sha.slice(0, 7)}</span>
                <span className="hx-t" title={commit.title}>
                  {commit.title}
                </span>
              </>
            }
            meta={
              <>
                <span className="hx-n">{plural(commit.files, "file")} · </span>
                <Counts additions={commit.additions} deletions={commit.deletions} />
              </>
            }
          />
        ))}
        {folded > 0 && (
          <li className="hx-row hx-more">
            <button
              type="button"
              className="hx-sel"
              onClick={() => {
                setShowAll(true);
              }}
            >
              <span className="hx-dot" aria-hidden="true">
                <i />
              </span>
              <span className="hx-t">Show {plural(folded, "older commit")}</span>
            </button>
          </li>
        )}
        <HistoryRow
          kind="base"
          selected={false}
          label={<span className="hx-t code-branch">{baseName(data)}</span>}
          meta="base"
        />
      </ol>
    </section>
  );
}

/** One commit: who made it and when, its full message, and a step to the one before or after. */
function CommitCard({
  data,
  sha,
  onScope,
}: {
  data: StreamCode;
  sha: string;
  onScope: (scope: CodeScope) => void;
}) {
  const index = data.commits.findIndex((commit) => commit.sha === sha);
  const commit = data.commits[index];
  if (commit === undefined) return null;
  // Newest first: the previous commit is the next one down.
  const older = data.commits[index + 1];
  const newer = index > 0 ? data.commits[index - 1] : undefined;
  return (
    <section className="hx" aria-label="Commit">
      <div className="hx-h">
        <b>Commit</b>
        <span className="hx-sha">{commit.sha.slice(0, 7)}</span>
        <span>
          {index + 1} of {data.commits.length}
        </span>
        <span className="hx-h-fill" />
        <IconButton
          size="compact"
          label="Previous commit"
          title="Previous commit"
          disabled={older === undefined}
          onClick={() => {
            if (older) onScope({ type: "commit", sha: older.sha });
          }}
        >
          <ChevronIcon className="lens-back" />
        </IconButton>
        <IconButton
          size="compact"
          label="Next commit"
          title="Next commit"
          disabled={newer === undefined}
          onClick={() => {
            if (newer) onScope({ type: "commit", sha: newer.sha });
          }}
        >
          <ChevronIcon />
        </IconButton>
        <Button
          variant="ghost"
          size="compact"
          onClick={() => {
            onScope({ type: "committed" });
          }}
        >
          All commits
        </Button>
      </div>
      <div className="lens-card-body">
        <p className="lens-card-title">{commit.title}</p>
        <p className="lens-card-meta">
          {commit.author} ·{" "}
          <span title={absoluteDate(commit.committedAt)}>{relativeTime(commit.committedAt)}</span>
        </p>
        {commit.body.trim() !== "" && <pre className="code-commit-body">{commit.body}</pre>}
      </div>
    </section>
  );
}

/** The turn the last-turn changes came from: its session, when, and what was asked. */
function TurnCard({
  data,
  onOpenSession,
}: {
  data: StreamCode;
  onOpenSession: (id: SessionId, turnId?: string) => void;
}) {
  const turn = data.lastTurn;
  if (turn === null)
    return (
      <section className="hx" aria-label="Turn">
        <div className="hx-h">
          <b>Turn</b>
          <span>No turn has changed any files yet.</span>
        </div>
      </section>
    );
  return (
    <section className="hx" aria-label="Turn">
      <div className="hx-h">
        <b>Turn</b>
        <span className="lens-card-session">{plainText(turn.sessionTitle)}</span>
        <span title={absoluteDate(turn.completedAt)}>· {relativeTime(turn.completedAt)}</span>
        <span className="hx-h-fill" />
        <Button
          variant="outline"
          size="compact"
          onClick={() => {
            onOpenSession(turn.sessionId);
          }}
        >
          Open session
        </Button>
      </div>
      <div className="lens-card-body">
        {turn.prompt.trim() !== "" && (
          <blockquote className="lens-prompt">{turn.prompt}</blockquote>
        )}
        <p className="lens-card-meta">
          {plural(data.files.length, "file")} changed in this turn
          {turn.truncated && " · some diffs were cut short when recorded"}
        </p>
      </div>
    </section>
  );
}

function HistoryRow({
  kind,
  selected,
  onSelect,
  label,
  meta,
  away = false,
}: {
  /** There's nothing for it to show: it closes, and opens again when there is. */
  away?: boolean;
  kind: "all" | "wip" | "commit" | "base";
  selected: boolean;
  onSelect?: () => void;
  label: ReactNode;
  meta?: ReactNode;
}) {
  return (
    <li
      className={`hx-row hx-${kind}${selected ? " hx-selected" : ""}${away ? " hx-away" : ""}`}
      aria-hidden={away || undefined}
      inert={away}
    >
      <button
        type="button"
        className="hx-sel"
        disabled={onSelect === undefined}
        aria-current={selected ? "true" : undefined}
        onClick={onSelect}
      >
        <span className="hx-dot" aria-hidden="true">
          <i />
        </span>
        {label}
      </button>
      {meta !== undefined && <span className="hx-meta">{meta}</span>}
    </li>
  );
}

function Counts({ additions, deletions }: { additions: number; deletions: number }) {
  return (
    <span className="diff-counts">
      {(additions > 0 || deletions === 0) && <span className="diff-add">+{additions}</span>}
      {deletions > 0 && <span className="diff-delete">−{deletions}</span>}
    </span>
  );
}

const languages: Record<string, string> = {
  ts: "TypeScript",
  tsx: "TypeScript",
  js: "JavaScript",
  jsx: "JavaScript",
  rs: "Rust",
  json: "JSON",
  css: "CSS",
  html: "HTML",
  sql: "SQL",
  py: "Python",
  go: "Go",
  yaml: "YAML",
  yml: "YAML",
  md: "Markdown",
  sh: "Shell",
};

/** One diff row's height, from `.code-diff`, for files not drawn yet. */
const ROW_PX = 20;

/** Highlighted lines by language and text: lenses share most lines, and refreshes repeat them. */
const highlighted = new Map<string, string>();
const HIGHLIGHTS_KEPT = 50_000;

function highlightLine(text: string, language: string): string {
  const key = `${language}\n${text}`;
  const known = highlighted.get(key);
  if (known !== undefined) return known;
  const html = highlightCode(text, language).html;
  if (highlighted.size >= HIGHLIGHTS_KEPT) highlighted.clear();
  highlighted.set(key, html);
  return html;
}

/** Whether an element scrolls its content up and down right now. */
const scrolls = (element: HTMLElement) =>
  element.scrollHeight > element.clientHeight &&
  /auto|scroll/.test(windowOf(element).getComputedStyle(element).overflowY);

/**
 * Whether an element is within a couple of screens of view, and its height
 * when it last left: what stands in for it until it comes back. One that was
 * `drawn` a moment ago starts in view.
 */
function useNearView<T extends HTMLElement>(drawn = false) {
  const ref = useRef<T>(null);
  const [view, setView] = useState<{ near: boolean; height: number | null }>(() => ({
    near: drawn || typeof IntersectionObserver === "undefined",
    height: null,
  }));
  useEffect(() => {
    const element = ref.current;
    if (element === null) return;
    // An undocked panel's window has its own; the main window's never sees it.
    const view = windowOf(element);
    if (typeof view.IntersectionObserver === "undefined") return;
    // The margin reaches past the panel that scrolls the page, not just the
    // window; which panel that is depends on the layout's width.
    let root = element.closest(".code-diff")?.parentElement ?? null;
    while (root !== null && !scrolls(root)) root = root.parentElement;
    const observer = new view.IntersectionObserver(
      (entries) => {
        const entry = entries.at(-1);
        if (entry === undefined) return;
        setView((current) =>
          entry.isIntersecting
            ? current.near
              ? current
              : { near: true, height: current.height }
            : current.near
              ? { near: false, height: entry.boundingClientRect.height }
              : current,
        );
      },
      { root, rootMargin: "1600px 0px" },
    );
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);
  return { ref, ...view };
}

interface FileFoldRequest {
  paths: string[];
  open: boolean;
}

interface FileDiffProps {
  /** How many of someone's own edits have been typed into this file. */
  edits: number;
  /** The file just got its first change by hand, or lost its last. */
  entering: boolean;
  leaving: boolean;
  /** The card has finished opening or closing. */
  onSettled: (path: string) => void;
  onCollapse: (path: string) => void;
  findingTarget: FindingTarget | null;
  arrival: FindingTarget | null;
  foldRequest: FileFoldRequest | null;
  streamId: string;
  file: CodeFile;
  /** The edit typing into this file, or marking it as being written. */
  live: LiveEdit | null;
  /** When `live` was last looked at. */
  now: number;
  stage: boolean | null;
  /** The diff holds the whole file, so its contents can be copied. */
  copyable: boolean;
  busy: boolean;
  onStage: (paths: string[], stage: boolean) => void;
}

/**
 * One changed file: a NEW or MOD chip, its path and counts, then its hunks.
 * Only rows near the screen are drawn, and a refresh that finds nothing new
 * keeps the same file, so nothing redraws.
 */
const FileDiff = memo(FileDiffCard);

/** What a file's staging chip says. */
const STAGING: Record<CodeStaging, string> = {
  staged: "Staged",
  unstaged: "Unstaged",
  partly: "Partly staged",
};

/** A file's card in the Code tab drawn in `container`. */
function fileCard(container: HTMLElement, path: string) {
  return container.querySelector<HTMLDetailsElement>(`.dfile[data-path="${CSS.escape(path)}"]`);
}

/**
 * Opens a file's card and scrolls it to the top of the tab, smoothly. A tab
 * that just switched in is still laying out, so it waits two frames, then
 * corrects once if what loaded meanwhile moved the card.
 */
function glideToFile(container: HTMLElement, path: string) {
  const view = windowOf(container);
  const smooth = !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const find = () => fileCard(container, path);
  const glide = (behavior: ScrollBehavior) => {
    find()?.scrollIntoView({ block: "start", behavior });
  };
  view.requestAnimationFrame(() => {
    view.requestAnimationFrame(() => {
      const card = find();
      if (!card) return;
      card.open = true;
      glide(smooth ? "smooth" : "auto");
      card.classList.remove("dfile-flash");
      view.requestAnimationFrame(() => {
        card.classList.add("dfile-flash");
      });
      view.setTimeout(() => {
        const moved = find();
        const scroller = moved?.closest(".stream-tab-scroll");
        if (!moved || !scroller) return;
        const offset = moved.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
        const room = scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop;
        if (Math.abs(offset) > 4 && (offset < 0 || room > 1)) glide(smooth ? "smooth" : "auto");
      }, 450);
    });
  });
}

function useDiffScroll(ref: RefObject<HTMLDivElement | null>, dep: unknown) {
  const [edges, setEdges] = useState({ left: false, right: false });
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) return;
    const update = () => {
      const left = el.scrollLeft > 1;
      const right = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
      setEdges((current) =>
        current.left === left && current.right === right ? current : { left, right },
      );
    };
    update();
    el.addEventListener("scroll", update, { passive: true });
    const view = windowOf(el);
    const observer =
      typeof view.ResizeObserver === "undefined" ? null : new view.ResizeObserver(update);
    observer?.observe(el);
    if (el.firstElementChild instanceof HTMLElement) observer?.observe(el.firstElementChild);
    return () => {
      el.removeEventListener("scroll", update);
      observer?.disconnect();
    };
  }, [ref, dep]);
  return edges;
}

function FileDiffCard({
  streamId,
  file,
  live,
  now,
  stage,
  copyable,
  busy,
  onStage,
  foldRequest,
  findingTarget,
  arrival,
  onCollapse,
  edits,
  entering,
  leaving,
  onSettled,
}: FileDiffProps) {
  const target = file.comments.some((comment) => comment.id === findingTarget?.id)
    ? findingTarget
    : null;
  const [openedFor, setOpenedFor] = useState({ target, arrival });
  const collapseKey = `mergetray.diffCollapsed.${JSON.stringify([streamId, file.path])}`;
  const [open, setOpen] = useState(
    () => target !== null || arrival !== null || readStored(collapseKey) !== "true",
  );
  if (openedFor.target !== target || openedFor.arrival !== arrival) {
    setOpenedFor({ target, arrival });
    if (
      (target !== null && openedFor.target !== target) ||
      (arrival !== null && openedFor.arrival !== arrival)
    )
      setOpen(true);
  }
  const [foldedAt, setFoldedAt] = useState(foldRequest);
  if (foldRequest !== foldedAt) {
    setFoldedAt(foldRequest);
    if (foldRequest?.paths.includes(file.path)) setOpen(foldRequest.open);
  }
  const language = languages[file.path.split(".").at(-1) ?? ""] ?? "Plain text";
  const phase = live === null ? null : phaseOf(live, now);
  const typing = live !== null && phase === "typing" && !reducedMotion();
  const width = useMemo(
    () =>
      file.hunks.reduce(
        (widest, hunk) =>
          hunk.lines.reduce(
            (w, line) => Math.max(w, String(Math.max(line.oldLine ?? 0, line.newLine ?? 0)).length),
            widest,
          ),
        2,
      ),
    [file],
  );
  // Unchanged runs you've opened, by row: they stay open while scrolled away.
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const expand = useCallback((key: string) => {
    setExpanded((current) => new Set(current).add(key));
  }, []);
  // A new comment being written, under the line it's on.
  const [draft, setDraft] = useState<CommentDraft | null>(null);
  // A posted comment's composer stays until its thread arrives, then the
  // two swap in the same render, so nothing blinks out between them.
  const [posted, setPosted] = useState<string | null>(null);
  if (posted !== null && file.comments.some((c) => c.id === posted)) {
    setPosted(null);
    setDraft(null);
  }
  const comment = useCallback(
    (line: CodeLine) => {
      const old = line.kind === "deletion";
      const number = old ? line.oldLine : line.newLine;
      if (number === null) return;
      setDraft({
        path: file.path,
        side: old ? "old" : "new",
        line: number,
        lineText: line.text,
        body: "",
      });
    },
    [file.path],
  );
  // Threads by the line they're anchored to; the rest are outdated.
  const threads = useMemo(() => {
    const byLine = new Map<string, CodeComment[]>();
    for (const c of file.comments) {
      if (c.anchor === null) continue;
      const key = `${c.side}:${String(c.anchor)}`;
      byLine.set(key, [...(byLine.get(key) ?? []), c]);
    }
    return byLine;
  }, [file.comments]);
  const outdated = file.comments.filter((c) => c.anchor === null);
  // Every unchanged run at once, from the header.
  const [allOpen, setAllOpen] = useState(false);
  const chunks = useMemo(
    () => diffChunks(file, expanded, allOpen, new Set(threads.keys())),
    [file, expanded, allOpen, threads],
  );
  const items = useMemo(() => chunks.flat(), [chunks]);
  // Comments sit between the rows, so a file with some just changes.
  const { rows: typedRows, typing: beingTyped } = useTypedRows(items, {
    edits,
    entering,
    leaving,
    still: file.isNew || live !== null || file.comments.length > 0 || draft !== null,
  });
  const [typedOnce, setTypedOnce] = useState(false);
  if (typedRows !== null && !typedOnce) setTypedOnce(true);
  const card = useRef<HTMLDetailsElement>(null);
  const [arrived] = useState(entering);
  const settle = useCallback(() => {
    onSettled(file.path);
  }, [onSettled, file.path]);
  useCardMotion(
    card,
    leaving ? (beingTyped ? null : "out") : entering && arrived ? "in" : null,
    settle,
  );
  const canOpenAll =
    !file.isNew &&
    (allOpen ||
      expanded.size > 0 ||
      chunks.some((items) => items.some((item) => item.kind === "gap")));

  const diffRef = useRef<HTMLDivElement>(null);
  const diffEdges = useDiffScroll(diffRef, chunks);

  return (
    <details
      ref={card}
      className={typing && live.before === null ? "dfile dfile-arriving" : "dfile"}
      data-path={file.path}
      open={open || typing || typedRows !== null}
      onToggle={(event) => {
        const next = event.currentTarget.open;
        if (next === open) return;
        setOpen(next);
        writeStored(collapseKey, String(!next));
        if (!next) onCollapse(file.path);
      }}
    >
      <summary>
        <span className="dfile-main">
          <ChevronIcon className="dfile-chevron" />
          <span className={file.isNew ? "dfile-chip dfile-chip-new" : "dfile-chip"}>
            {file.isNew ? "NEW" : "MOD"}
          </span>
          <span
            className="dfile-path"
            title={file.oldPath !== null ? `${file.oldPath} → ${file.path}` : file.path}
          >
            {file.oldPath !== null && (
              <>
                <span className="dfile-path-part">{file.oldPath}</span>
                <span className="dfile-path-arrow" aria-hidden="true">
                  {" → "}
                </span>
              </>
            )}
            <span className="dfile-path-part">{file.path}</span>
          </span>
          <span
            className="dfile-copy"
            onClick={(event) => {
              // Copy without opening or closing the file.
              event.preventDefault();
              event.stopPropagation();
            }}
          >
            {copyable && !file.binary && hasContents(file) && (
              <CopyButton text={() => fileContents(file)} what="file contents" />
            )}
          </span>
        </span>
        <span className="dfile-meta">
          {file.comments.length > 0 && (
            <span className="comment-chip">{commentChipLabel(file.comments)}</span>
          )}
          {(phase === "writing" || typing) && (
            <span className="dfile-writing">
              Writing
              <Spinner size="micro" label="Writing" />
            </span>
          )}
          {file.conflicted && <span className="wip-badge">Conflict</span>}
          {file.staging !== null && <span className="wip-badge">Uncommitted</span>}
          {file.staging !== null && (
            <span className={`stage-chip stage-chip-${file.staging}`}>{STAGING[file.staging]}</span>
          )}
          {canOpenAll && (
            <button
              type="button"
              className="dx-all"
              aria-pressed={allOpen}
              title={allOpen ? "Collapse unchanged lines" : "Expand all"}
              aria-label={allOpen ? "Collapse unchanged lines" : "Expand all lines"}
              onClick={(event) => {
                // The header folds the card; this button mustn't.
                event.preventDefault();
                if (allOpen) setExpanded(new Set());
                setAllOpen(!allOpen);
              }}
            >
              <ExpandAllLinesIcon />
            </button>
          )}
          <Counts additions={file.additions} deletions={file.deletions} />
          {stage !== null && (
            <button
              type="button"
              className="dfile-stage"
              disabled={busy}
              aria-label={`${stage ? "Stage" : "Unstage"} ${file.path}`}
              onClick={(event) => {
                event.preventDefault();
                onStage([file.path], stage);
              }}
            >
              {stage ? "Stage" : "Unstage"}
            </button>
          )}
        </span>
      </summary>
      {outdated.length > 0 && (
        <div className="outdated-comments">
          {outdated.map((c) => (
            <CommentThread key={c.id} comment={c} />
          ))}
        </div>
      )}
      {typing ? (
        <TypingDiff file={file} edit={live} now={now} language={language} width={width} />
      ) : file.binary ? (
        <p className="code-diff-empty">Binary file changed.</p>
      ) : file.hunks.length === 0 ? (
        <p className="code-diff-empty">
          {file.conflicted
            ? "Unresolved merge conflict. No text changes in this lens."
            : phase === "writing"
              ? "Being written."
              : "File metadata changed. No text changes."}
        </p>
      ) : (
        <div
          className="code-diff-frame"
          data-scroll-left={diffEdges.left ? "true" : undefined}
          data-scroll-right={diffEdges.right ? "true" : undefined}
        >
          <div
            ref={diffRef}
            className="code-diff"
            data-nw={Math.min(width, 6)}
            tabIndex={0}
            role="region"
            aria-label={`Diff for ${file.path}`}
          >
            <div className="code-in">
              {typedRows !== null && (
                <TypedRows rows={typedRows} language={language} opening={entering} />
              )}
              {(typedRows === null ? chunks : []).map((items, index) => (
                <DiffChunk
                  drawn={typedOnce}
                  // Opening or closing everything changes every chunk's height.
                  key={`${String(index)}:${String(allOpen)}:${String(expanded.size)}`}
                  items={items}
                  language={language}
                  onExpand={expand}
                  threads={threads}
                  findingId={target?.id ?? null}
                  draft={
                    draft !== null &&
                    items.some((item) => item.kind === "line" && draftOn(draft, item.line))
                      ? draft
                      : null
                  }
                  onComment={comment}
                  onDraft={setDraft}
                  onPosted={setPosted}
                />
              ))}
            </div>
          </div>
        </div>
      )}
    </details>
  );
}

/** How often a file being typed out takes its next part. */
const TYPING_FRAME_MS = 40;

const reducedMotion = () =>
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * A file's diff typing out: the lines it had already show whole, the new
 * ones type in a part at a time, and the card follows the line being typed.
 */
function TypingDiff({
  file,
  edit,
  now,
  language,
  width,
}: {
  file: CodeFile;
  edit: LiveEdit;
  now: number;
  language: string;
  width: number;
}) {
  const [clock, setClock] = useState(now);
  useEffect(() => {
    const timer = setInterval(() => {
      setClock(Date.now());
    }, TYPING_FRAME_MS);
    return () => {
      clearInterval(timer);
    };
  }, []);
  const shown = typedLines(
    edit.lines,
    Math.max(clock, now) - (edit.typeFrom ?? now),
    edit.typeFor,
    edit.settled,
  ).lines;
  // Folded as the finished diff is, so the card keeps the shape it ends with.
  const rows = useMemo(() => foldedRows(file), [file]);
  const typed = useRef<HTMLDivElement>(null);
  const count = shown.length;
  const tail = shown.at(-1)?.text.length ?? 0;
  useLayoutEffect(() => {
    typed.current?.querySelector(".l.typing")?.scrollIntoView({ block: "nearest" });
  }, [count, tail]);
  return (
    <div
      className="code-diff"
      data-nw={Math.min(width, 6)}
      role="region"
      aria-label={`Writing ${file.path}`}
      ref={typed}
    >
      <div className="code-in">
        {rows.map((row) => {
          const line = shown[row.at];
          if (line === undefined) return null;
          return row.kind === "line" ? (
            <Line
              key={row.at}
              line={line}
              language={language}
              caret={row.at === shown.length - 1}
            />
          ) : (
            <GapRow key={`${row.kind}:${String(row.at)}`} label={row.label} />
          );
        })}
      </div>
    </div>
  );
}

/** A file's rows while someone's own edit is typed into them. */
function TypedRows({
  rows,
  language,
  opening,
}: {
  rows: TypedRow[];
  language: string;
  /** The whole card is opening, so its rows don't as well. */
  opening: boolean;
}) {
  const body = useRef<HTMLDivElement>(null);
  const [whole] = useState(opening);
  // Bring the line being typed into view, unless it's there already.
  const writing = rows.find((row) => row.caret !== null)?.id;
  useEffect(() => {
    if (writing === undefined) return;
    const line = body.current?.querySelector(".typing-at");
    const view = line?.closest(".stream-tab-scroll")?.getBoundingClientRect();
    if (!line || !view) return;
    const { top, bottom } = line.getBoundingClientRect();
    if (top < view.top + 48 || bottom > view.bottom - 24)
      line.scrollIntoView({ block: "center", inline: "nearest", behavior: "smooth" });
  }, [writing]);
  return (
    <div className="typed-rows" ref={body}>
      {rows.map(({ id, item, motion, caret }) => {
        const moves = motion === null || (whole && motion === "in") ? "" : ` row-${motion}`;
        return item.kind === "line" ? (
          <Line key={id} line={item.line} language={language} caretAt={caret} moves={moves} />
        ) : (
          <GapRow
            key={id}
            label={item.label}
            moves={moves}
            {...(item.kind === "gap" && { hidden: item.lines.length, onExpand: nothing })}
          />
        );
      })}
    </div>
  );
}

const nothing = () => undefined;

/** A run of a file's rows, drawn while it's near the screen. */
const DiffChunk = memo(function DiffChunk({
  drawn,
  items,
  language,
  onExpand,
  threads,
  findingId,
  draft,
  onComment,
  onDraft,
  onPosted,
}: {
  /** These rows were on screen a moment ago, so they're drawn right away. */
  drawn: boolean;
  items: DiffItem[];
  language: string;
  onExpand: (key: string) => void;
  threads: ReadonlyMap<string, CodeComment[]>;
  findingId: string | null;
  draft: CommentDraft | null;
  onComment: (line: CodeLine) => void;
  onDraft: (draft: CommentDraft | null) => void;
  onPosted: (id: string) => void;
}) {
  const { ref, near, height } = useNearView<HTMLDivElement>(drawn);
  // Keep interacted chunks mounted so scrolling preserves comment drafts.
  const [interacted, setInteracted] = useState(false);
  const targeted =
    findingId !== null &&
    items.some(
      (item) =>
        item.kind === "line" &&
        threadKeys(item.line).some((key) =>
          threads.get(key)?.some((comment) => comment.id === findingId),
        ),
    );
  if (!near && !interacted && !targeted) {
    return <div ref={ref} style={{ height: height ?? items.length * ROW_PX }} />;
  }
  return (
    <div
      ref={ref}
      onFocusCapture={() => {
        setInteracted(true);
      }}
    >
      {items.map((item) =>
        item.kind === "header" ? (
          <GapRow key={item.key} label={item.label} />
        ) : item.kind === "line" ? (
          <Fragment key={item.key}>
            <Line line={item.line} language={language} onComment={onComment} />
            {threadKeys(item.line)
              .flatMap((key) => threads.get(key) ?? [])
              .map((c) => (
                <CommentThread key={c.id} comment={c} />
              ))}
            {draft !== null && draftOn(draft, item.line) && (
              <CommentComposer
                draft={draft}
                onChange={(body) => {
                  onDraft({ ...draft, body });
                }}
                onClose={() => {
                  onDraft(null);
                }}
                onPosted={onPosted}
              />
            )}
          </Fragment>
        ) : (
          <GapRow
            key={item.key}
            label={item.label}
            hidden={item.lines.length}
            onExpand={() => {
              onExpand(item.key);
            }}
          />
        ),
      )}
    </div>
  );
});

/** The `side:line` keys a line's comment threads are under. */
function threadKeys(line: CodeLine): string[] {
  const keys: string[] = [];
  if (line.kind !== "deletion" && line.newLine !== null) keys.push(`new:${String(line.newLine)}`);
  if (line.kind !== "addition" && line.oldLine !== null) keys.push(`old:${String(line.oldLine)}`);
  return keys;
}

/** Whether a new comment is being written on this line. */
const draftOn = (draft: CommentDraft, line: CodeLine) =>
  draft.side === "old"
    ? line.kind === "deletion" && line.oldLine === draft.line
    : line.kind !== "deletion" && line.newLine === draft.line;

/** A band between changes: the hunk's `@@` line, and a button that shows what it hides. */
function GapRow({
  label,
  onExpand,
  hidden,
  moves = "",
}: {
  /** The class for how it's moving, if it is. */
  moves?: string;
  label: string;
  onExpand?: () => void;
  hidden?: number;
}) {
  return (
    <div className={`l gx${moves}`}>
      <span className="gxb">
        {onExpand && (
          <button
            type="button"
            className="gxbtn"
            title={`Expand ${plural(hidden ?? 0, "line")}`}
            aria-label={`Show ${plural(hidden ?? 0, "hidden line")}`}
            onClick={onExpand}
          >
            <ExpandLinesIcon />
          </button>
        )}
      </span>
      <span className="tx">{label}</span>
    </div>
  );
}

/** One diff line. It redraws only if the line itself changes. */
const Line = memo(function Line({
  line,
  language,
  onComment,
  caret = false,
  caretAt = null,
  moves = "",
}: {
  /** How many characters come before the cursor, while an edit is typed into it. */
  caretAt?: number | null;
  /** The class for how it's moving, if it is. */
  moves?: string;
  line: CodeLine;
  language: string;
  /** Opens a new comment on this line. */
  onComment?: (line: CodeLine) => void;
  /** The line is being typed: show the cursor at its end. */
  caret?: boolean;
}) {
  // A line partway typed changes every frame; keep it out of the shared cache.
  const partway = caret || caretAt !== null;
  const html = partway
    ? highlightCode(line.text, language).html
    : highlightLine(line.text, language);
  const kind = line.kind === "addition" ? " p" : line.kind === "deletion" ? " m" : "";
  return (
    <div
      className={`l${kind}${caret ? " typing" : ""}${caretAt === null ? "" : " typing-at"}${moves}`}
    >
      <span className="n">{line.oldLine}</span>
      <span className="n">{line.newLine}</span>
      <span className="dmk">
        {line.kind === "addition" ? "+" : line.kind === "deletion" ? "−" : ""}
        {onComment && line.kind !== "no_newline" && (
          <button
            type="button"
            className="addc"
            data-vimium-ignore=""
            title="Comment on this line"
            aria-label={`Comment on line ${String(line.newLine ?? line.oldLine ?? "")}`}
            onClick={() => {
              onComment(line);
            }}
          >
            +
          </button>
        )}
      </span>
      <code className="tx" dangerouslySetInnerHTML={{ __html: html }} />
      {caretAt !== null && (
        <i
          className="typed-caret"
          style={{
            left: `calc(var(--nw) * 2 + 24px + ${String(columnsBefore(line.text, caretAt))}ch)`,
          }}
        />
      )}
    </div>
  );
});

/** How wide the first characters of a line are, with tabs as wide as the browser draws them. */
function columnsBefore(text: string, count: number): number {
  let columns = 0;
  for (const char of Array.from(text).slice(0, count))
    columns += char === "\t" ? 8 - (columns % 8) : 1;
  return columns;
}
