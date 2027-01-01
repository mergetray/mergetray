import { createContext, useContext, useEffect, useRef, useState, type ReactNode } from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, usePullRequestAvatar, useStreamDeviceContext } from "../api/queries";
import type { CheckRun } from "../bindings/CheckRun";
import type { CodeComment } from "../bindings/CodeComment";
import type { ChecksState } from "../bindings/ChecksState";
import type { Deployment } from "../bindings/Deployment";
import type { PullRequest } from "../bindings/PullRequest";
import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";
import type { PullRequestTimelineItem } from "../bindings/PullRequestTimelineItem";
import type { ReviewThread } from "../bindings/ReviewThread";
import type { StreamDetail } from "../bindings/StreamDetail";
import { createBlockEditor, type BlockEditor } from "../lib/blockEditor";
import { absoluteDate, relativeTime } from "../lib/format";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import {
  CommitIcon,
  ChatIcon,
  CheckIcon,
  ChevronIcon,
  CloseIcon,
  LinkIcon,
  MergeIcon,
  MoreIcon,
  PullRequestIcon,
} from "./Icons";
import { Menu } from "./Menu";
import { GitHubProse, TaskPullRequest, type TaskTarget } from "./GitHubProse";
import { StatusSpinner } from "./StatusDot";

/** Which open review threads a person kept for an agent to address. */
interface ThreadChoices {
  streamId: string;
  kept: ReadonlySet<string>;
  toggle: (id: string) => void;
}

const ThreadChoicesContext = createContext<ThreadChoices | null>(null);

/** Keep or resolve each open review thread, then address the kept ones. */
export function useThreadChoices(detail: StreamDetail, pr: PullRequest) {
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const open = new Set(
    pr.snapshot.reviewThreads.flatMap((t) => (t.resolved || t.id === null ? [] : [t.id])),
  );
  // A thread resolved since, here or on GitHub, isn't kept any more.
  const kept = new Set([...picked].filter((id) => open.has(id)));
  const choices: ThreadChoices = {
    streamId: detail.summary.stream.id,
    kept,
    toggle: (id) => {
      const next = new Set(kept);
      if (!next.delete(id)) next.add(id);
      setPicked(next);
    },
  };
  return choices;
}

export function ThreadChoicesProvider({
  choices,
  children,
}: {
  choices: ThreadChoices;
  children: ReactNode;
}) {
  return <ThreadChoicesContext value={choices}>{children}</ThreadChoicesContext>;
}

/** Starts a coding session on the kept threads, and only those. */
export function AddressKeptThreads({
  choices,
  demotePrimary = false,
}: {
  choices: ThreadChoices;
  demotePrimary?: boolean;
}) {
  const dispatch = useDispatch();
  const count = choices.kept.size;
  if (count === 0) return null;
  return (
    <>
      <Button
        variant={demotePrimary ? "outline" : "solid"}
        loading={dispatch.isPending}
        disabled={dispatch.isPending}
        onClick={() => {
          dispatch.mutate({
            type: "address_pull_request_comments",
            streamId: choices.streamId,
            threadIds: [...choices.kept],
          });
        }}
      >
        Address comments ({count})
      </Button>
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}

/** Keep an open thread for the agent, or resolve it on GitHub. */
function ThreadChoice({ id }: { id: string }) {
  const choices = useContext(ThreadChoicesContext);
  const resolve = useDispatch();
  if (choices === null) return null;
  const kept = choices.kept.has(id);
  return (
    <>
      <Button
        size="compact"
        aria-pressed={kept}
        title="Keep it for the agent to address"
        onClick={() => {
          choices.toggle(id);
        }}
      >
        {kept ? "Kept" : "Keep"}
      </Button>
      <Button
        size="compact"
        loading={resolve.isPending}
        disabled={resolve.isPending}
        title="Resolve it on GitHub without changing the code"
        onClick={() => {
          resolve.mutate({
            type: "resolve_review_threads",
            streamId: choices.streamId,
            threadIds: [id],
          });
        }}
      >
        Resolve
      </Button>
      {resolve.error && <ErrorNotice error={apiErrorOf(resolve.error)} />}
    </>
  );
}

function When({ at, dot = true }: { at: string; dot?: boolean }) {
  const time = Date.parse(at);
  if (Number.isNaN(time)) return null;
  return (
    <time className="prp-time" dateTime={at} title={absoluteDate(time)}>
      {dot ? "· " : ""}
      {relativeTime(time)}
    </time>
  );
}

function OpenLink({ url, label }: { url: string; label: string }) {
  return (
    <button type="button" className="prp-a" onClick={() => void backend.openUrl(url)}>
      {label}
    </button>
  );
}

/** The timeline's avatar addresses by login, from the snapshot it shows. */
const AvatarUrls = createContext<PullRequestSnapshot["avatars"]>({});

/**
 * A person's or bot's mark on the timeline's rail: their GitHub avatar, or
 * their initials while it loads, when there's none, or when it won't show.
 */
export function Avatar({
  login,
  bot = false,
  url,
}: {
  login: string | null;
  bot?: boolean;
  /** The avatar's address; the timeline's own when not given. */
  url?: string | undefined;
}) {
  const deviceId = useStreamDeviceContext();
  const known = useContext(AvatarUrls);
  const address = url ?? (login === null ? undefined : known[login]);
  const image = usePullRequestAvatar(address ?? null, deviceId);
  const [broken, setBroken] = useState<string | null>(null);
  const src = image.data ?? null;
  return (
    <span className="prp-av" data-bot={bot ? "true" : undefined} aria-hidden="true">
      {src !== null && src !== broken ? (
        <img
          src={src}
          alt=""
          draggable={false}
          onError={() => {
            setBroken(src);
          }}
        />
      ) : (
        (login ?? "?")
          .replace(/\[bot\]$/, "")
          .slice(0, 2)
          .toUpperCase()
      )}
    </span>
  );
}

function Who({ item }: { item: PullRequestTimelineItem }) {
  return (
    <>
      <b>{item.actor ?? "Someone"}</b>
      {item.actorIsBot && <span className="prp-bot">Bot</span>}
    </>
  );
}

interface ThreadLinks {
  comments: ReadonlyMap<string, CodeComment>;
  onShowComment: ((id: string) => void) | undefined;
}
const ThreadLinksContext = createContext<ThreadLinks>({
  comments: new Map(),
  onShowComment: undefined,
});

/** Task boxes in a comment or review tick that comment on GitHub. */
function itemTasks(item: PullRequestTimelineItem): { tasks?: TaskTarget } {
  return item.id === null ? {} : { tasks: { commentId: item.id, access: item.viewerEdit } };
}

/** A thread shows its first comment, so its boxes tick that comment. */
function threadTasks(thread: ReviewThread): { tasks?: TaskTarget } {
  const first = thread.threadComments[0];
  return first?.body === thread.body
    ? { tasks: { commentId: first.id, access: first.viewerEdit } }
    : {};
}

function Thread({ thread }: { thread: ReviewThread }) {
  const links = useContext(ThreadLinksContext);
  const linked = thread.id === null ? undefined : links.comments.get(thread.id);
  const done = thread.resolved;
  const [open, setOpen] = useState(!done);
  const where = thread.line === null ? "" : `line ${String(thread.line)}`;
  return (
    <div className="prc" data-done={done ? "true" : undefined}>
      <div className="prc-h">
        <span className="prc-path">{thread.path ?? "file"}</span>
        <span className="prc-ln">{where}</span>
        {done && <span className="prc-st">✓ Resolved</span>}
        {linked?.github?.pendingSync === true && (
          <span className="ct-gh-pending">Not posted to GitHub</span>
        )}
        {thread.outdated && !done && <span className="prc-ln">Outdated</span>}
        <span className="prp-spacer" />
        {done && (
          <button
            type="button"
            className="prp-a"
            onClick={() => {
              setOpen(!open);
            }}
          >
            {open ? "Hide" : "Show"}
          </button>
        )}
        {linked !== undefined && links.onShowComment !== undefined && (
          <button
            type="button"
            className="prp-a"
            onClick={() => {
              links.onShowComment?.(linked.id);
            }}
          >
            Open in Code
          </button>
        )}
        {thread.url !== null && <OpenLink url={thread.url} label="View on GitHub" />}
        {!done && thread.id !== null && <ThreadChoice id={thread.id} />}
      </div>
      {open && (
        <>
          {thread.diffHunk !== "" && (
            <div className="prc-code">
              {thread.diffHunk.split("\n").map((line, index, lines) => (
                <div
                  key={index}
                  className="prc-l"
                  data-kind={
                    line.startsWith("+") ? "add" : line.startsWith("-") ? "del" : undefined
                  }
                  data-target={index === lines.length - 1 ? "true" : undefined}
                >
                  {line}
                </div>
              ))}
            </div>
          )}
          <div className="prc-body">
            <b>{thread.author ?? "Someone"}</b>
            <GitHubProse body={thread.body} {...threadTasks(thread)} />
            {thread.comments > 1 && (
              <span className="prp-time">
                {thread.comments - 1} {thread.comments === 2 ? "reply" : "replies"}
              </span>
            )}
          </div>
        </>
      )}
    </div>
  );
}

function Card({
  item,
  verb,
  badge,
  tone,
  children,
}: {
  item: PullRequestTimelineItem;
  verb: string;
  badge?: ReactNode;
  tone?: "approved" | "changes";
  children?: ReactNode;
}) {
  return (
    <li className="prp-item">
      <Avatar login={item.actor} bot={item.actorIsBot} />
      <div className="prp-card" data-tone={tone}>
        <div className="prp-card-h">
          <Who item={item} />
          <span>{verb}</span>
          {badge}
          {item.editedAt !== null && <span className="prp-by">· edited</span>}
          <span className="prp-spacer" />
          <When at={item.occurredAt} dot={false} />
          {item.url !== null && (
            <button
              type="button"
              className="prp-icon-link"
              title="Open on GitHub"
              aria-label="Open on GitHub"
              onClick={() => {
                if (item.url !== null) void backend.openUrl(item.url);
              }}
            >
              <LinkIcon />
            </button>
          )}
        </div>
        {children}
      </div>
    </li>
  );
}

function Event({ icon, tone, children }: { icon: ReactNode; tone?: string; children: ReactNode }) {
  return (
    <li className="prp-ev">
      <span className="prp-ic" data-tone={tone}>
        {icon}
      </span>
      <div className="prp-ev-main">{children}</div>
    </li>
  );
}

type Entry =
  | { kind: "item"; item: PullRequestTimelineItem }
  | { kind: "commits"; items: PullRequestTimelineItem[] };

/** Timeline items, with runs of commits by the same person grouped like GitHub groups them. */
function entries(timeline: PullRequestTimelineItem[]): Entry[] {
  const out: Entry[] = [];
  for (const item of timeline) {
    const last = out.at(-1);
    if (item.kind === "commit" && last?.kind === "commits" && last.items[0]?.actor === item.actor)
      last.items.push(item);
    else if (item.kind === "commit") out.push({ kind: "commits", items: [item] });
    else out.push({ kind: "item", item });
  }
  return out;
}

function TimelineEntry({
  item,
  threads,
  base,
}: {
  item: PullRequestTimelineItem;
  threads: ReviewThread[];
  base: string;
}) {
  switch (item.kind) {
    case "comment":
      return (
        <Card item={item} verb="commented">
          {item.body !== "" && (
            <div className="prp-card-b">
              <GitHubProse body={item.body} {...itemTasks(item)} />
            </div>
          )}
        </Card>
      );
    case "review": {
      const approved = item.reviewState === "approved";
      const changes = item.reviewState === "changes_requested";
      return (
        <Card
          item={item}
          verb={approved ? "approved these changes" : changes ? "requested changes" : "reviewed"}
          {...(approved || changes
            ? {
                tone: approved ? ("approved" as const) : ("changes" as const),
                badge: (
                  <span className="prp-badge" data-tone={approved ? "approved" : "changes"}>
                    {approved ? "Approved" : "Changes requested"}
                  </span>
                ),
              }
            : {})}
        >
          {item.body !== "" && (
            <div className="prp-card-b">
              <GitHubProse body={item.body} {...itemTasks(item)} />
            </div>
          )}
          {threads.length > 0 && (
            <div className="prp-threads">
              {threads.map((thread) => (
                <Thread key={thread.id ?? thread.createdAt} thread={thread} />
              ))}
            </div>
          )}
        </Card>
      );
    }
    case "commit":
      return null;
    case "merged":
      return (
        <Event icon={<MergeIcon />} tone="merged">
          <span>
            <b>{item.actor ?? "Someone"}</b> merged{" "}
            {item.sha !== null && (
              <>
                commit <code>{item.sha}</code>{" "}
              </>
            )}
            into <code>{base}</code> <When at={item.occurredAt} />
          </span>
        </Event>
      );
    case "removed_from_merge_queue":
      return (
        <Event icon={<PullRequestIcon />}>
          <span>
            {item.text} <When at={item.occurredAt} />
          </span>
        </Event>
      );
    case "deployed":
      return (
        <Event icon={<PullRequestIcon />} tone="deployed">
          <span className="prp-ev-row">
            <span>
              <b>{item.actor ?? "Someone"}</b> deployed to{" "}
              <b>{item.environment ?? "an environment"}</b> <When at={item.occurredAt} />
            </span>
            {item.url !== null && (
              <Button
                size="compact"
                onClick={() => {
                  if (item.url !== null) void backend.openUrl(item.url);
                }}
              >
                View deployment
              </Button>
            )}
          </span>
        </Event>
      );
    case "closed":
      return (
        <Event icon={<CloseIcon />} tone="closed">
          <span>
            <b>{item.actor ?? "Someone"}</b> closed this pull request <When at={item.occurredAt} />
          </span>
        </Event>
      );
    case "reopened":
    case "ready_for_review":
    case "converted_to_draft":
    case "review_requested":
    case "other": {
      const verb: Record<typeof item.kind, string> = {
        reopened: "reopened this pull request",
        ready_for_review: "marked this pull request as ready for review",
        converted_to_draft: "converted this pull request to a draft",
        review_requested: item.text.replace(/^\S+ /, ""),
        other: item.text,
      };
      return (
        <Event icon={item.kind === "ready_for_review" ? <CheckIcon /> : <PullRequestIcon />}>
          <span>
            {item.kind !== "other" && <b>{item.actor ?? "Someone"} </b>}
            {verb[item.kind]} <When at={item.occurredAt} />
          </span>
        </Event>
      );
    }
  }
}

/**
 * GitHub's conversation after the description, oldest first: grouped commits,
 * reviews with their threads, comments, deployments and events. Renders list
 * items for the timeline the description starts.
 */
export function PullRequestTimeline({
  pr,
  localComments,
  onShowComment,
}: {
  pr: PullRequest;
  localComments?: ReadonlyMap<string, CodeComment>;
  onShowComment?: (id: string) => void;
}) {
  const s = pr.snapshot;
  const reviews = new Set(s.timeline.flatMap((item) => (item.id === null ? [] : [item.id])));
  const threadsOf = (id: string | null) =>
    id === null ? [] : s.reviewThreads.filter((thread) => thread.reviewId === id);
  // Threads whose review is older than the timeline GitHub returned, or that has none.
  const loose = s.reviewThreads.filter(
    (thread) => thread.reviewId === null || !reviews.has(thread.reviewId),
  );
  return (
    <ThreadLinksContext value={{ comments: localComments ?? new Map(), onShowComment }}>
      <TaskPullRequest value={pr}>
        <AvatarUrls.Provider value={s.avatars}>
          {entries(s.timeline).map((entry, index) =>
            entry.kind === "commits" ? (
              <Event key={`commits-${String(index)}`} icon={<CommitIcon />}>
                <span>
                  <b>{entry.items[0]?.actor ?? "Someone"}</b> added{" "}
                  {entry.items.length === 1 ? "1 commit" : `${String(entry.items.length)} commits`}{" "}
                  <When at={entry.items.at(-1)?.occurredAt ?? ""} />
                </span>
                <ul className="prp-commits">
                  {entry.items.map((commit, at) => (
                    <li key={`${commit.occurredAt}-${String(at)}`}>
                      {commit.sha !== null && <code className="prp-sha">{commit.sha}</code>}
                      <span>{commit.text.replace(/^Commit: /, "")}</span>
                    </li>
                  ))}
                </ul>
              </Event>
            ) : (
              <TimelineEntry
                key={`${entry.item.occurredAt}-${String(index)}`}
                item={entry.item}
                threads={threadsOf(entry.item.id)}
                base={s.baseBranch}
              />
            ),
          )}
          {loose.length > 0 && (
            <li className="prp-item">
              <span className="prp-av" aria-hidden="true">
                <ChatIcon />
              </span>
              <div className="prp-card">
                <div className="prp-card-h">
                  <b>Review comments</b>
                </div>
                <div className="prp-threads prp-threads-only">
                  {loose.map((thread) => (
                    <Thread key={thread.id ?? thread.createdAt} thread={thread} />
                  ))}
                </div>
              </div>
            </li>
          )}
        </AvatarUrls.Provider>
      </TaskPullRequest>
    </ThreadLinksContext>
  );
}

/** The newest deployment to each environment. */
function latestByEnvironment(deployments: Deployment[]): Deployment[] {
  const seen = new Set<string>();
  return deployments.filter((deployment) => {
    if (seen.has(deployment.environment)) return false;
    seen.add(deployment.environment);
    return true;
  });
}

/** Where the branch is deployed, from any app that reports GitHub deployments. */
export function DeploymentsBox({ pr }: { pr: PullRequest }) {
  const [open, setOpen] = useState(false);
  const s = pr.snapshot;
  if (s.deployments.length === 0) return null;
  const latest = latestByEnvironment(s.deployments);
  const building = latest.filter((deployment) => deployment.state === "building");
  const active = s.deployments.filter((deployment) => deployment.state === "active");
  const failed = latest.filter((deployment) => deployment.state === "failed");
  const names = (list: Deployment[]) => list.map((deployment) => deployment.environment).join(", ");
  const count = `${String(active.length)} active ${active.length === 1 ? "deployment" : "deployments"}`;
  const [title, sub] =
    failed.length > 0
      ? [`Deploying to ${names(failed)} failed`, ""]
      : building.length > 0 && active.length > 0
        ? ["This branch was successfully deployed", `${count} (outdated) · a new one is building`]
        : building.length > 0
          ? [`Deploying to ${names(building)}…`, ""]
          : active.length > 0
            ? ["This branch was successfully deployed", count]
            : ["No active deployments", ""];
  return (
    <section className="prp-deploy" aria-label="Deployments">
      <div className="prp-dep-top">
        <span className="prp-dep-ring" data-live={building.length > 0 ? "true" : undefined}>
          {building.length > 0 && active.length === 0 ? (
            <StatusSpinner label="Deploying" />
          ) : (
            <PullRequestIcon />
          )}
        </span>
        <div className="prp-row-t">
          <b>{title}</b>
          {sub !== "" && <span>{sub}</span>}
        </div>
        <button
          type="button"
          className="prp-a"
          aria-expanded={open}
          onClick={() => {
            setOpen(!open);
          }}
        >
          {open ? "Hide environments" : "Show environments"}
        </button>
      </div>
      {open &&
        latest.map((deployment) => (
          <div key={deployment.environment} className="prp-env">
            <span className="prp-env-t">
              <b>{deployment.environment}</b> — <code>{deployment.sha.slice(0, 7)}</code>{" "}
              {DEPLOYMENT_STATE[deployment.state]} <When at={deployment.updatedAt} dot={false} />
              {deployment.creator !== null && (
                <>
                  {" "}
                  by <b>{deployment.creator}</b>
                </>
              )}
            </span>
            {deployment.url !== null && (
              <Button
                size="compact"
                onClick={() => {
                  if (deployment.url !== null) void backend.openUrl(deployment.url);
                }}
              >
                View deployment
              </Button>
            )}
          </div>
        ))}
    </section>
  );
}

const DEPLOYMENT_STATE: Record<Deployment["state"], string> = {
  building: "building",
  active: "deployed",
  failed: "failed",
  inactive: "inactive",
};

type RowState = "ok" | "todo" | "warn" | "live" | "fail";

const CHECK_ROW: Record<ChecksState, RowState> = {
  none: "todo",
  pending: "live",
  failing: "fail",
  passing: "ok",
};

function RowIcon({ state }: { state: RowState }) {
  return (
    <span className="pr-st" data-state={state}>
      {state === "ok" ? (
        <CheckIcon />
      ) : state === "live" ? (
        <StatusSpinner label="In progress" />
      ) : state === "fail" ? (
        <CloseIcon />
      ) : (
        <i />
      )}
    </span>
  );
}

function list(logins: string[]): string {
  return logins.map((login) => `@${login}`).join(", ");
}

function plural(count: number, word: string): string {
  return `${String(count)} ${word}${count === 1 ? "" : "s"}`;
}

/** `fixed`: open threads for agent comments already closed here. GitHub
 *  resolves them when the re-review of the fixes is posted. */
function reviewsRow(s: PullRequestSnapshot, fixed: number): [RowState, string, string] {
  const open = s.unresolvedThreads - fixed;
  const fixedHere = `${plural(fixed, "comment")} fixed here, still open on GitHub`;
  if (s.changesRequestedBy.length > 0) {
    const pushedSince =
      s.headSha !== "" &&
      s.changesRequestedOn.length === s.changesRequestedBy.length &&
      s.changesRequestedOn.every((commit) => commit !== s.headSha);
    return pushedSince
      ? [
          "todo",
          "Changed since the last review",
          `${list(s.changesRequestedBy)} reviewed an earlier version`,
        ]
      : [
          "warn",
          `${list(s.changesRequestedBy)} requested changes`,
          open === 0 && fixed > 0 ? fixedHere : plural(open, "open comment"),
        ];
  }
  if (open > 0)
    return [
      "warn",
      plural(open, "open comment"),
      fixed > 0 ? `${String(fixed)} more fixed here, still open on GitHub` : "",
    ];
  if (fixed > 0)
    return [
      "todo",
      `${plural(fixed, "comment")} fixed here`,
      "Still open on GitHub until the re-review is posted",
    ];
  if (s.approvedBy.length > 0) return ["ok", `${list(s.approvedBy)} approved`, "No open comments"];
  if (s.reviewRequestedFrom.length > 0) return ["todo", "Waiting on reviewers", ""];
  return [
    "todo",
    "No reviews yet",
    s.isDraft
      ? "Mark it ready, then ask the agent or a teammate to review."
      : "Ask the agent or a teammate to review.",
  ];
}

function checksRow(s: PullRequestSnapshot): [RowState, string] {
  switch (s.checks.state) {
    case "none":
      return ["todo", "No checks reported"];
    case "pending":
      return ["live", "Some checks haven’t completed yet"];
    case "failing":
      return ["fail", "Some checks failed"];
    case "passing":
      return ["ok", "All checks have passed"];
  }
}

/** Why it can't merge yet, most pressing first; null when nothing blocks.
 *  `fixed` open threads are for agent comments already closed here. */
function mergeBlocker(s: PullRequestSnapshot, ahead: boolean, fixed: number): string | null {
  const open = s.unresolvedThreads - fixed;
  if (open > 0) return plural(open, "open review comment");
  if (fixed > 0)
    return ahead
      ? `Push the fixes and re-review to resolve ${plural(fixed, "comment")} on GitHub`
      : `Re-review to resolve ${plural(fixed, "fixed comment")} on GitHub`;
  if (ahead) return "Push your latest changes first";
  if (s.mergeable === "conflicting") return "This branch has conflicts with the base branch";
  if (s.checks.state === "pending") return "Checks are still running";
  if (s.checks.state === "failing") return "A check is failing";
  if (s.reviewDecision === "changes_requested") return "Changes were requested";
  if (s.reviewDecision === "review_required") return "A review is required";
  if (s.mergeState === "blocked" && s.mergeable === "mergeable" && s.checks.state === "none")
    return "Checks haven’t run yet";
  if (s.mergeState === "blocked") return "Branch protection blocks merging";
  if (s.mergeState === "behind") return "The branch is behind its base";
  return null;
}

function mergeQueueRejection(s: PullRequestSnapshot): string | null {
  if (s.state !== "open" || s.inMergeQueue || s.autoMerge || s.isDraft) return null;
  for (let i = s.timeline.length - 1; i >= 0; i -= 1) {
    const item = s.timeline[i];
    if (item === undefined) continue;
    if (item.kind === "commit") return null;
    if (item.kind === "removed_from_merge_queue") {
      if (
        item.actorIsBot &&
        item.actor === "github-merge-queue" &&
        item.mergeQueueRemovalReason !== undefined &&
        item.mergeQueueRemovalReason !== "merged" &&
        item.mergeQueueRemovalReason !== "stack_invalidated"
      ) {
        return item.mergeQueueRemovalReason;
      }
      return null;
    }
  }
  return null;
}

function mergeRow(
  s: PullRequestSnapshot,
  ahead: boolean,
  fixed: number,
): [RowState, string, string] {
  if (s.state === "merged") return ["ok", `Merged into ${s.baseBranch}`, ""];
  if (s.state === "closed") return ["todo", "Closed without merging", "Reopen it to keep going."];
  if (s.isDraft)
    return [
      "todo",
      "This pull request is still a draft",
      "Checks run now, but nobody is asked to review until you mark it ready.",
    ];
  if (s.inMergeQueue) return ["live", "In the merge queue", "GitHub is checking it before merging"];
  if (s.autoMerge) {
    const blocker = mergeBlocker(s, ahead, fixed);
    if (blocker === null || blocker === "Checks are still running")
      return [
        "live",
        "Auto-merge is on",
        blocker === null ? "Merging on GitHub" : "Merges on GitHub once checks pass",
      ];
    return ["warn", "Merging is blocked", blocker];
  }
  const blocker = mergeBlocker(s, ahead, fixed);
  if (blocker !== null) return ["warn", "Merging is blocked", blocker];
  const rejection = mergeQueueRejection(s);
  if (rejection !== null)
    return ["fail", "Removed from the merge queue", rejection.replaceAll("_", " ")];
  return ["ok", "Ready to merge", "Checks passing"];
}

function Row({
  state,
  title,
  sub,
  children,
}: {
  state: RowState;
  title: string;
  sub?: string;
  children?: ReactNode;
}) {
  return (
    <div className="prp-row" data-state={state}>
      <RowIcon state={state} />
      <div className="prp-row-t">
        <b>{title}</b>
        {sub !== undefined && sub !== "" && <span>{sub}</span>}
        {children}
      </div>
    </div>
  );
}

/** Worst first, like GitHub's checks list. */
const CHECK_SECTIONS: readonly { state: ChecksState; one: string; many: string }[] = [
  { state: "failing", one: "failing check", many: "failing checks" },
  { state: "none", one: "check with no result", many: "checks with no result" },
  { state: "pending", one: "in progress check", many: "in progress checks" },
  { state: "passing", one: "successful check", many: "successful checks" },
];

/** Each check under its outcome. Successful checks fold away while others
 *  need a look; details live in each check's menu. */
function CheckSections({ runs }: { runs: readonly CheckRun[] }) {
  const sections = CHECK_SECTIONS.map((section) => ({
    ...section,
    runs: runs.filter((run) => run.state === section.state),
  })).filter((section) => section.runs.length > 0);
  return (
    <div className="prp-checks">
      {sections.map((section) => (
        <CheckSection
          key={section.state}
          label={section.runs.length === 1 ? section.one : section.many}
          runs={section.runs}
          defaultOpen={section.state !== "passing" || sections.length === 1}
        />
      ))}
    </div>
  );
}

/** One outcome's checks. Whether it starts open is decided when the section
 *  appears; after that only the user opens or closes it, so refreshes that
 *  add or remove other sections never override their choice. */
function CheckSection({
  label,
  runs,
  defaultOpen,
}: {
  label: string;
  runs: readonly CheckRun[];
  defaultOpen: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <details
      className="prp-checks-sec"
      open={open}
      onToggle={(event) => {
        setOpen(event.currentTarget.open);
      }}
    >
      <summary>
        {String(runs.length)} {label}
        <ChevronIcon className="prp-checks-chev" />
      </summary>
      <ul>
        {runs.map((run) => (
          <li key={run.name}>
            <RowIcon state={CHECK_ROW[run.state]} />
            <span className="prp-check-name" title={run.name}>
              {run.name}
            </span>
            <span className="prp-check-menu">
              {run.url !== null && <CheckMenu url={run.url} name={run.name} />}
            </span>
          </li>
        ))}
      </ul>
    </details>
  );
}

function CheckMenu({ url, name }: { url: string; name: string }) {
  return (
    <Menu
      label={`More for ${name}`}
      title="More"
      icon={<MoreIcon className="size-3.5" />}
      items={[{ label: "View details", onSelect: () => void backend.openUrl(url) }]}
      variant="ghost"
      size="micro"
      align="end"
    />
  );
}

/** Reviews, checks, and whether it can merge, like GitHub's merge box. */
export function MergeBox({
  pr,
  ahead,
  fixed,
  children,
  mergeActions,
}: {
  pr: PullRequest;
  ahead: boolean;
  /** Open threads for agent comments already closed here. */
  fixed: number;
  /** Buttons that belong with the review row, such as an agent review. */
  children?: ReactNode;
  /** Merge actions that belong with the merge row, like GitHub's merge box. */
  mergeActions?: ReactNode;
}) {
  const s = pr.snapshot;
  const [reviewState, reviewTitle, reviewSub] = reviewsRow(s, fixed);
  const [checkState, checkTitle] = checksRow(s);
  const [mergeState, mergeTitle, mergeSub] = mergeRow(s, ahead, fixed);
  const counts = [
    s.checks.passed > 0 ? `${String(s.checks.passed)} successful` : null,
    s.checks.failed > 0 ? `${String(s.checks.failed)} failing` : null,
    s.checks.pending > 0 ? `${String(s.checks.pending)} in progress` : null,
  ]
    .filter((part) => part !== null)
    .join(", ");
  return (
    <section className="prp-box" aria-label="Merge status">
      {s.state === "open" && (
        <>
          <Row state={reviewState} title={reviewTitle} sub={reviewSub}>
            {s.reviewRequestedFrom.length > 0 && (
              <div className="prp-rqs">
                {s.reviewRequestedFrom.map((login) => (
                  <span key={login} className="prp-rq">
                    <Avatar login={login} url={s.avatars[login]} />@{login}{" "}
                    <span className="prp-time">· review requested</span>
                  </span>
                ))}
              </div>
            )}
            {children}
          </Row>
          <Row state={checkState} title={checkTitle} sub={counts} />
          {s.checks.runs.length > 0 && <CheckSections runs={s.checks.runs} />}
        </>
      )}
      <Row state={mergeState} title={mergeTitle} sub={mergeSub}>
        {mergeActions}
      </Row>
    </section>
  );
}

/** Add a comment to the pull request's conversation. ⌘↩ posts it. */
export function PullRequestCommentBox({ detail, pr }: { detail: StreamDetail; pr: PullRequest }) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<BlockEditor | null>(null);
  const [body, setBody] = useState("");
  const comment = useDispatch();
  const merged = pr.snapshot.state === "merged";
  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const instance = createBlockEditor(element, "", {
      label: "Comment",
      placeholder: "Add a comment…",
      scrollArea: element.closest<HTMLElement>(".stream-tab-scroll"),
      onChange: setBody,
    });
    editor.current = instance;
    return () => {
      instance.destroy();
      editor.current = null;
    };
  }, [pr.id, merged]);
  if (merged) return null;
  return (
    <form
      className="prp-cmp"
      aria-label="Add a comment"
      onSubmit={(event) => {
        event.preventDefault();
        editor.current?.flush();
        const text = (editor.current?.markdown() ?? body).trim();
        if (text === "" || comment.isPending) return;
        comment.mutate(
          { type: "comment_on_pull_request", streamId: detail.summary.stream.id, body: text },
          {
            onSuccess: () => {
              editor.current?.load("");
              setBody("");
            },
          },
        );
      }}
    >
      <div className="prp-cmp-h">Add a comment</div>
      <div className="prp-cmp-box">
        <div ref={host} className="prp-ed prp-cmp-ed" />
        <div className="prp-cmp-bar">
          <span className="prp-cmp-hint">⌘↩ to comment</span>
          <span className="prp-spacer" />
          <Button
            type="submit"
            loading={comment.isPending}
            disabled={comment.isPending || body.trim() === ""}
          >
            Comment
          </Button>
        </div>
      </div>
      {comment.isError && <ErrorNotice error={apiErrorOf(comment.error)} />}
    </form>
  );
}
