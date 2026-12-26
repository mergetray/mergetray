import { TextArea } from "./TextArea";
import { useEffect, useRef, useState, type ReactNode } from "react";

import { apiErrorOf, backend } from "../api";
import {
  useDispatch,
  useLoadCommentImage,
  useStreamCode,
  useStreamDeviceContext,
} from "../api/queries";
import type { PullRequest } from "../bindings/PullRequest";
import type { StreamDetail } from "../bindings/StreamDetail";
import { createBlockEditor, type BlockEditor } from "../lib/blockEditor";
import { setTask, tickedTask } from "../lib/markdownTasks";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { MergeIcon, PullRequestIcon } from "./Icons";
import { GitHubProse, TaskPullRequest } from "./GitHubProse";
import { submitOnEnter } from "../lib/submitShortcut";
import { Avatar } from "./PullRequestTimeline";

interface Text {
  title: string;
  body: string;
}

/**
 * The pull request page's header and timeline: the title, state and what
 * merges into what, then the description as the timeline's first card, then
 * `children` (the rest of the timeline). The title and description are edited
 * in place and saved to GitHub. If GitHub's text changes while you're
 * editing, saving is refused and GitHub's version is shown beside yours.
 */
export function PullRequestDocument({
  detail,
  pr,
  notices,
  children,
}: {
  detail: StreamDetail;
  pr: PullRequest;
  /** What needs doing before the conversation, such as pushing. */
  notices?: ReactNode;
  children?: ReactNode;
}) {
  const s = pr.snapshot;
  const editable = s.state !== "merged" && s.viewerIsAuthor;
  const github = { title: s.title, body: s.body };
  // What you're writing, and what GitHub had when you started. Null when you haven't changed anything.
  const [draft, setDraft] = useState<Text | null>(null);
  const [from, setFrom] = useState<Text | null>(null);
  const latest = useRef(github);
  useEffect(() => {
    latest.current = { title: s.title, body: s.body };
  });
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<BlockEditor | null>(null);
  // While you haven't changed anything: the editor's copy of GitHub's description, and the
  // description it copies (as it will be once your ticks are saved).
  const shown = useRef<{ github: string; editor: string } | null>(null);
  // The description each of your ticks still on its way leaves on GitHub, in order. While
  // they save, GitHub's text passes through each of them before reaching `shown`'s.
  const ticking = useRef<string[]>([]);
  const deviceId = useStreamDeviceContext();
  const save = useDispatch();
  const refresh = useDispatch();
  const loadImage = useLoadCommentImage(deviceId);
  const showGitHub = (instance: BlockEditor, body: string) => {
    instance.load(body);
    shown.current = { github: body, editor: instance.markdown() };
    ticking.current = [];
  };
  const draftRef = useRef(draft);
  useEffect(() => {
    draftRef.current = draft;
  });
  // Ticks save one at a time, each from the text the one before it left.
  const tick = useDispatch(
    () => {
      // Refused, perhaps because GitHub's text changed: undo it and fetch GitHub's latest.
      if (editor.current !== null && draftRef.current === null)
        showGitHub(editor.current, latest.current.body);
      refresh.mutate({ type: "refresh_pull_request", pullRequestId: pr.id });
    },
    { scope: { id: `pull-request-description-tasks:${pr.id}` } },
  );

  const change = (next: Partial<Text>) => {
    shown.current = null;
    setFrom((started) => started ?? latest.current);
    setDraft((current) => ({ ...(current ?? latest.current), ...next }));
  };
  // With nothing else changed, ticking a box in the editor ticks it on GitHub, as GitHub does.
  const changeBody = (body: string) => {
    const base = shown.current;
    const ticked = base === null ? null : tickedTask(base.github, base.editor, body);
    if (base === null || ticked === null || !s.viewerEdit?.allowed) {
      change({ body });
      return;
    }
    const saving = setTask(base.github, ticked.index, ticked.checked) ?? base.github;
    shown.current = { github: saving, editor: body };
    ticking.current = [...ticking.current, saving];
    tick.mutate({
      type: "set_pull_request_task",
      streamId: pr.streamId,
      commentId: null,
      index: ticked.index,
      checked: ticked.checked,
      fromBody: base.github,
    });
  };
  const onBody = useRef(changeBody);
  useEffect(() => {
    onBody.current = changeBody;
  });
  const discard = () => {
    setDraft(null);
    setFrom(null);
    save.reset();
    if (editor.current !== null) showGitHub(editor.current, latest.current.body);
  };

  useEffect(() => {
    const element = host.current;
    if (!element || !editable) return;
    const instance = createBlockEditor(element, latest.current.body, {
      label: "Pull request description",
      placeholder: "Add a description…",
      scrollArea: element.closest<HTMLElement>(".stream-tab-scroll"),
      remoteImages: loadImage,
      onChange: (body) => {
        onBody.current(body);
      },
    });
    editor.current = instance;
    shown.current = { github: latest.current.body, editor: instance.markdown() };
    return () => {
      instance.destroy();
      editor.current = null;
      shown.current = null;
    };
    // The editor is made once per pull request; GitHub's later text loads below.
  }, [pr.id, editable, loadImage]);

  // GitHub's description changed and you aren't editing: show it.
  useEffect(() => {
    const instance = editor.current;
    if (!instance || draft !== null) return;
    // Your ticks saved: the editor already shows them.
    if (shown.current?.github === s.body) {
      ticking.current = [];
      return;
    }
    // Some of your ticks saved and the rest are on their way: leave the editor showing them all.
    const saved = ticking.current.indexOf(s.body);
    if (saved >= 0) {
      ticking.current = ticking.current.slice(saved + 1);
      return;
    }
    // Changed some other way, as by a bot.
    ticking.current = [];
    if (instance.hasFocus()) {
      // Not reloaded under your cursor, so its boxes may no longer be GitHub's.
      shown.current = null;
      return;
    }
    if (instance.markdown() !== s.body) showGitHub(instance, s.body);
    else shown.current = { github: s.body, editor: s.body };
  }, [s.body, draft]);

  const changed =
    draft !== null && from !== null && (draft.title !== from.title || draft.body !== from.body);
  const conflict = from !== null && (s.title !== from.title || s.body !== from.body);
  const state = s.state === "open" && s.isDraft ? "draft" : s.state;
  const who = s.viewerIsAuthor ? "You" : (s.author ?? "Someone");
  const commits = s.timeline.filter((item) => item.kind === "commit").length;

  return (
    <form
      className="prp-text"
      onSubmit={(event) => {
        event.preventDefault();
        if (!changed || draft.title.trim() === "" || save.isPending) return;
        editor.current?.flush();
        save.mutate(
          {
            type: "edit_pull_request",
            streamId: detail.summary.stream.id,
            number: s.number,
            title: draft.title,
            body: editor.current?.markdown() ?? draft.body,
            fromTitle: from.title,
            fromBody: from.body,
          },
          {
            onSuccess: () => {
              setDraft(null);
              setFrom(null);
            },
            // Most likely GitHub's text changed: fetch it so both versions show.
            onError: () => {
              refresh.mutate({ type: "refresh_pull_request", pullRequestId: pr.id });
            },
          },
        );
      }}
    >
      <header className="prp-head">
        <h2 className="prp-title">
          {/* The hidden copy sizes the textarea to its wrapped text. */}
          <span className="prp-title-fit" data-value={draft?.title ?? s.title}>
            <TextArea
              className="prp-title-in"
              variant="ghost"
              label="Pull request title"
              rows={1}
              value={draft?.title ?? s.title}
              readOnly={!editable}
              onKeyDown={submitOnEnter}
              onChange={(value) => {
                change({ title: value.replace(/\r?\n/g, " ") });
              }}
            />
          </span>
          <button
            type="button"
            className="prp-num"
            title="Open pull request on GitHub"
            onClick={() => void backend.openUrl(s.url)}
          >
            #{s.number}
          </button>
          <span className="prp-state" data-state={state}>
            {state === "merged" ? <MergeIcon /> : <PullRequestIcon />}
            {state === "merged"
              ? "Merged"
              : state === "draft"
                ? "Draft"
                : state === "closed"
                  ? "Closed"
                  : "Open"}
          </span>
          <DiffStat additions={s.additions} deletions={s.deletions} />
        </h2>
        <div className="prp-sub">
          <span>
            <b>{who}</b>{" "}
            {s.state === "merged"
              ? "merged"
              : s.viewerIsAuthor
                ? "want to merge"
                : "wants to merge"}{" "}
            {commits > 0 && `${String(commits)} ${commits === 1 ? "commit" : "commits"} `}into{" "}
            <code>{s.baseBranch}</code> from <code>{s.headBranch}</code>
          </span>
        </div>
      </header>
      {notices}
      <ol className="prp-tl">
        <li className="prp-item">
          <Avatar login={s.author} url={s.author === null ? undefined : s.avatars[s.author]} />
          <div className="prp-card">
            <div className="prp-card-h">
              <b>{who}</b>
              <span>opened this pull request{s.isDraft ? " as a draft" : ""}</span>
            </div>
            <div className="prp-card-b">
              {editable ? (
                <div ref={host} className="prp-ed" />
              ) : s.body.trim() === "" ? (
                <p className="detail-empty">No description.</p>
              ) : (
                <TaskPullRequest value={pr}>
                  <GitHubProse body={s.body} tasks={{ commentId: null, access: s.viewerEdit }} />
                </TaskPullRequest>
              )}
              {conflict && (
                <div className="pr-text-conflict" role="status">
                  <p>
                    <strong>Changed on GitHub while you were editing.</strong> Copy what you need
                    from yours, then start again from GitHub&apos;s version.
                  </p>
                  {s.title !== from.title && <p className="pr-text-conflict-title">{s.title}</p>}
                  {s.body.trim() === "" ? (
                    <p className="detail-empty">No description.</p>
                  ) : (
                    <GitHubProse body={s.body} />
                  )}
                </div>
              )}
              {changed && (
                <div className="pr-text-save">
                  <Button
                    type="submit"
                    variant="solid"
                    loading={save.isPending}
                    disabled={save.isPending || draft.title.trim() === ""}
                  >
                    Save to GitHub
                  </Button>
                  <Button disabled={save.isPending} onClick={discard}>
                    {conflict ? "Use GitHub's version" : "Discard"}
                  </Button>
                </div>
              )}
              {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
            </div>
          </div>
        </li>
        {children}
        <li className="prp-end" aria-hidden="true" />
      </ol>
    </form>
  );
}

/** Whether the worktree has commits the open pull request doesn't. */
export function usePullRequestAhead(detail: StreamDetail, pr: PullRequest): boolean {
  const s = pr.snapshot;
  const code = useStreamCode(detail.summary.stream.id, { type: "branch" });
  const head = code.data?.commits[0]?.sha;
  return (
    s.state === "open" &&
    code.data?.branch === s.headBranch &&
    head !== undefined &&
    head !== s.headSha
  );
}

/** Push to #N, when the worktree has commits the pull request doesn't. */
export function PullRequestPush({
  detail,
  pr,
  ahead,
  demotePrimary = false,
}: {
  detail: StreamDetail;
  pr: PullRequest;
  ahead: boolean;
  demotePrimary?: boolean;
}) {
  const s = pr.snapshot;
  const push = useDispatch();
  if (s.state !== "open" || (!ahead && !push.isError)) return null;
  return (
    <div className="pr-push">
      {ahead && (
        <>
          <span>Your worktree has commits #{s.number} doesn&apos;t.</span>
          <Button
            variant={demotePrimary ? "outline" : "solid"}
            loading={push.isPending}
            disabled={push.isPending}
            onClick={() => {
              push.mutate({ type: "push_pull_request", streamId: detail.summary.stream.id });
            }}
          >
            Push to #{s.number}
          </Button>
        </>
      )}
      {push.isError && <ErrorNotice error={apiErrorOf(push.error)} />}
    </div>
  );
}

/** Close an open pull request, or reopen a closed one. `status` (when it
 *  was last checked) sits at the start. */
export function PullRequestFooter({
  detail,
  pr,
  status,
}: {
  detail: StreamDetail;
  pr: PullRequest;
  status?: ReactNode;
}) {
  const s = pr.snapshot;
  const dispatch = useDispatch();
  const streamId = detail.summary.stream.id;
  return (
    <div className="prp-foot">
      {status}
      <span className="prp-spacer" />
      {s.state === "merged" ? null : s.state === "open" ? (
        <Button
          loading={dispatch.isPending}
          disabled={dispatch.isPending}
          onClick={() => {
            dispatch.mutate({ type: "close_pull_request", streamId });
          }}
        >
          Close PR
        </Button>
      ) : (
        <Button
          loading={dispatch.isPending}
          disabled={dispatch.isPending}
          onClick={() => {
            dispatch.mutate({ type: "reopen_pull_request", streamId });
          }}
        >
          Reopen PR
        </Button>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </div>
  );
}

/** Additions and deletions, with GitHub's five squares of their proportion. */
function DiffStat({ additions, deletions }: { additions: number; deletions: number }) {
  const total = additions + deletions;
  const added = total === 0 ? 0 : Math.round((additions / total) * 5);
  const removed =
    deletions === 0 ? 0 : Math.min(5 - added, Math.max(1, Math.round((deletions / total) * 5)));
  return (
    <span className="prp-diff">
      {(additions > 0 || deletions === 0) && <span className="pr-a">+{additions}</span>}
      {deletions > 0 && <span className="pr-d">−{deletions}</span>}
      <span className="prp-diff-blocks" aria-hidden="true">
        {Array.from({ length: 5 }, (_, index) => (
          <span
            key={index}
            data-kind={index < added ? "added" : index < added + removed ? "removed" : undefined}
          />
        ))}
      </span>
    </span>
  );
}
