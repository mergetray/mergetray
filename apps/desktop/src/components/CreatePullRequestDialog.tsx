import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { TextInput } from "./TextInput";
import { useEffect, useRef, useState } from "react";

import { apiErrorOf } from "../api";
import { usePullRequestDraft, useDispatch, useStreamCode } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { draftPullRequest } from "../lib/pullRequestDraft";
import { sourceFacts } from "../lib/sources";
import { typeOut } from "../lib/typeOut";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { DescriptionEditor, type DescriptionEditorHandle } from "./DescriptionEditor";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { Spinner } from "./Spinner";

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/**
 * Push the stream's branch and open a pull request from it. An agent drafts
 * the title and description while the dialog waits, then types them out; you
 * can skip the wait and write your own from a template. The description is
 * edited as formatted text, or as Markdown in its own tab. Uncommitted files are
 * committed first unless you say not to.
 */
export function CreatePullRequestDialog({
  detail,
  onClose,
  onCreated,
}: {
  detail: StreamDetail;
  onClose: () => void;
  /** After the pull request opens, so its checks can be watched. */
  onCreated: () => void;
}) {
  const { stream } = detail.summary;
  const code = useStreamCode(stream.id, { type: "branch" });
  const dispatch = useDispatch();
  const drafted = usePullRequestDraft(stream.id);
  const [edited, setEdited] = useState<{ title: string; body: string } | null>(null);
  const [draft, setDraft] = useState(false);
  const [commitRemaining, setCommitRemaining] = useState(true);
  const titleRef = useRef<HTMLInputElement>(null);
  const descriptionRef = useRef<DescriptionEditorHandle>(null);
  const commits = code.data?.commits ?? [];
  const uncommitted = code.data?.uncommittedFiles ?? 0;
  const issue = detail.links[0] ? sourceFacts(detail.links[0].source).reference : null;
  const template = draftPullRequest({
    streamTitle: stream.title,
    intent: stream.intent,
    commits,
    files: code.data?.files ?? [],
    issue,
  });
  const agentDraft = drafted.data;
  const following = edited === null;
  const drafting = following && drafted.isPending;
  const message = edited ?? agentDraft ?? template;

  // The agent's draft types out once it lands. A click or any key shows it whole.
  const [typed, setTyped] = useState<ReturnType<typeof typeOut> | null>(null);
  const [skipped, setSkipped] = useState(false);
  const animate = agentDraft !== undefined && following && !skipped && !reducedMotion();
  useEffect(() => {
    if (!animate) return;
    const start = performance.now();
    let frame = requestAnimationFrame(function step() {
      const next = typeOut(agentDraft, performance.now() - start);
      setTyped(next);
      if (!next.done) frame = requestAnimationFrame(step);
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [animate, agentDraft]);
  const typing = animate && typed?.done !== true;
  useGlobalKeydown(
    () => {
      setSkipped(true);
    },
    { target: "document", capture: true, enabled: typing },
  );
  const landed = agentDraft !== undefined && following && !typing;

  const openPullRequest =
    detail.pullRequest?.snapshot.state === "closed" ? null : detail.pullRequest;
  const base = (code.data?.baseBranch ?? "").replace(/^origin\//, "");
  const canCreate =
    !dispatch.isPending &&
    !drafting &&
    !code.isPending &&
    !code.isError &&
    !code.isPlaceholderData &&
    (commits.length > 0 || (commitRemaining && uncommitted > 0)) &&
    message.title.trim() !== "" &&
    openPullRequest === null;
  const create = () => {
    if (!canCreate) return;
    dispatch.mutate(
      {
        type: "create_pull_request",
        streamId: stream.id,
        title: message.title,
        // Includes an edit the Preview is still about to report.
        body: descriptionRef.current?.current() ?? message.body,
        draft,
        commitRemaining: commitRemaining && uncommitted > 0,
      },
      {
        onSuccess: () => {
          onClose();
          onCreated();
        },
      },
    );
  };
  const writeOwn = () => {
    setEdited(template);
    requestAnimationFrame(() => titleRef.current?.focus());
  };
  const useAgentDraft = () => {
    setTyped(null);
    setSkipped(false);
    setEdited(null);
  };
  // Offered while you're still on the untouched template, so it never throws away your writing.
  const offerAgentDraft =
    agentDraft !== undefined &&
    edited !== null &&
    edited.title === template.title &&
    edited.body === template.body;
  const shown = typing ? (typed ?? { title: "", body: "" }) : message;
  return (
    <Modal
      open
      title="Create pull request"
      size="large"
      busy={dispatch.isPending}
      onClose={onClose}
      footer={
        <>
          <Button disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            className="button-primary"
            disabled={!canCreate}
            loading={dispatch.isPending || drafting}
            onClick={create}
          >
            {dispatch.isPending
              ? "Creating…"
              : drafting
                ? "Drafting…"
                : draft
                  ? "Create draft PR"
                  : "Create PR"}
          </Button>
        </>
      }
    >
      {code.isPending ? (
        <Spinner label="Loading changes" />
      ) : code.isError ? (
        <ErrorNotice error={apiErrorOf(code.error)} />
      ) : (
        <div className="commit-dialog create-pr-dialog">
          <p className="create-pr-route">
            <span className="font-mono">{code.data?.branch ?? "this branch"}</span> →{" "}
            <span className="font-mono">{base}</span> ·{" "}
            {commits.length === 1 ? "1 commit" : `${String(commits.length)} commits`}
          </p>
          {openPullRequest !== null && (
            <Notice size="compact">
              This stream already has pull request #{String(openPullRequest.snapshot.number)}.
            </Notice>
          )}
          {commits.length === 0 && uncommitted === 0 && (
            <Notice size="compact">Commit something first: a pull request needs a commit.</Notice>
          )}
          {drafted.isError && (
            <Notice size="compact" detail={apiErrorOf(drafted.error).detail ?? undefined}>
              Couldn’t draft with an agent: {apiErrorOf(drafted.error).message} Starting from the
              template.
            </Notice>
          )}
          <div
            className={`create-pr-compose${drafting ? " drafting" : ""}${typing ? " typing" : ""}${landed ? " landed" : ""}`}
            aria-busy={drafting || typing}
            onClick={
              typing
                ? () => {
                    setSkipped(true);
                  }
                : undefined
            }
          >
            {drafting ? (
              <>
                <div className="create-pr-status" role="status">
                  {/* The status text speaks for the region; the spinner is decoration. */}
                  <span className="flex shrink-0" aria-hidden="true">
                    <Spinner size="micro" label="Working" />
                  </span>
                  <span className="create-pr-status-text">Drafting the title and description</span>
                  <Button variant="link" size="compact" onClick={writeOwn}>
                    Write it myself
                  </Button>
                </div>
                <div className="create-pr-skeleton" aria-hidden="true">
                  <span className="create-pr-bone title" />
                  <span className="create-pr-bone" style={{ width: "34%" }} />
                  <span className="create-pr-bone" style={{ width: "92%" }} />
                  <span className="create-pr-bone" style={{ width: "78%" }} />
                  <span className="create-pr-bone" style={{ width: "28%" }} />
                  <span className="create-pr-bone" style={{ width: "64%" }} />
                </div>
              </>
            ) : (
              <>
                {typing ? (
                  // Shown while typing out; a click anywhere here finishes it. Assistive
                  // tech hears one announcement, then reads the finished fields.
                  <div className="create-pr-typed">
                    <p className="sr-only" role="status">
                      The agent’s draft is ready
                    </p>
                    <div className="commit-title" aria-hidden="true">
                      {shown.title}
                      {shown.body === "" && <span className="ai-caret" aria-hidden="true" />}
                    </div>
                  </div>
                ) : (
                  <TextInput
                    ref={titleRef}
                    className="commit-title"
                    label="Pull request title"
                    value={message.title}
                    onChange={(value) => {
                      setEdited({ ...message, title: value });
                    }}
                  />
                )}
                <DescriptionEditor
                  ref={descriptionRef}
                  label="Pull request description"
                  placeholder="Description (optional)"
                  value={message.body}
                  typed={typing ? shown.body : null}
                  onChange={(value) => {
                    setEdited({ ...message, body: value });
                  }}
                />
              </>
            )}
          </div>
          {offerAgentDraft && (
            <Button variant="link" size="compact" className="self-start" onClick={useAgentDraft}>
              Use the agent’s draft
            </Button>
          )}
          {uncommitted > 0 && (
            <Checkbox
              checked={commitRemaining}
              onChange={setCommitRemaining}
              label={
                uncommitted === 1
                  ? "Commit the 1 uncommitted file first"
                  : `Commit the ${String(uncommitted)} uncommitted files first`
              }
            />
          )}
          <Checkbox checked={draft} onChange={setDraft} label="Open as a draft" />
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        </div>
      )}
    </Modal>
  );
}
