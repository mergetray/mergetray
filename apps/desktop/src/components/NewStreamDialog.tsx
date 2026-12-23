import { repositoryLabel } from "../lib/repository";
import { Eyebrow } from "./Eyebrow";
import { Box } from "./Box";
import { useMutation } from "@tanstack/react-query";
import { useMemo, useState } from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch, useRepositories, useStreamDevice, useStreams } from "../api/queries";
import type { ApiError } from "../bindings/ApiError";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { LinearHandoff } from "../bindings/LinearHandoff";
import type { SourceResolution } from "../bindings/SourceResolution";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { handoffIntent, matchHandoffRepository } from "../lib/handoff";
import { sourceFacts } from "../lib/sources";
import { rememberTab } from "../lib/streamTabs";
import { buildForest, type StreamNode } from "../lib/tree";
import { SessionOptions } from "./ApprovalPicker";
import type { SessionChoice } from "./useSessionDraft";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { Field } from "./Field";
import { FieldRow } from "./FieldRow";
import { Form } from "./Form";
import { IssueLookup } from "./LinkIssueDialog";
import { Modal } from "./Modal";
import { Select } from "./Select";
import { SegmentedControl } from "./SegmentedControl";
import { ErrorNotice } from "./ErrorNotice";
import { IssueIcon, LightbulbIcon } from "./Icons";
import { Notice } from "./Notice";
import { TextInput } from "./TextInput";
import { TextArea } from "./TextArea";
import {
  LAUNCH_COLS,
  LAUNCH_ROWS,
  rememberedAgent,
  rememberedChoice,
  rememberChoice,
} from "./SessionsPanel";

export interface NewStreamDefaults {
  parentId: StreamId | null;
  repositoryId: RepositoryId | null;
}

interface NewStreamDialogProps {
  defaults: NewStreamDefaults;
  handoff: LinearHandoff | undefined;
  /** Why the stream ⌘N started couldn't be made; shown until the dialog tries again. */
  failed?: ApiError | undefined;
  onClose: () => void;
  onCreated: (id: StreamId) => void;
}

type Mode = "idea" | "issue" | "handoff";

const NONE = "";

export function NewStreamDialog({
  defaults,
  handoff,
  failed,
  onClose,
  onCreated,
}: NewStreamDialogProps) {
  const streams = useStreams();
  const dispatch = useDispatch();
  const [agent] = useState(() => rememberedAgent());
  const [choice, setChoice] = useState<SessionChoice>(() => rememberedChoice(agent));

  const [mode, setMode] = useState<Mode>(handoff ? "handoff" : "idea");
  const [reference, setReference] = useState("");
  const [title, setTitle] = useState(handoff?.identifier ?? "");
  const [intent, setIntent] = useState(handoff ? handoffIntent(handoff) : "");
  const [repositoryId, setRepositoryId] = useState<RepositoryId | null | undefined>(
    handoff ? undefined : defaults.repositoryId,
  );
  const [parentId, setParentId] = useState<StreamId | null>(defaults.parentId);
  const parentDeviceId = useStreamDevice(parentId);
  const repositories = useRepositories(parentDeviceId);
  const [localCheckout, setLocalCheckout] = useState(false);
  const [startWork, setStartWork] = useState(false);
  const [createdId, setCreatedId] = useState<StreamId | null>(null);

  const matchedRepository = matchHandoffRepository(
    handoff?.workDir ?? null,
    repositories.data?.map(({ repository }) => repository) ?? [],
  );
  const selectedRepositoryId =
    repositoryId === undefined ? (matchedRepository?.id ?? null) : repositoryId;
  const selectedRepository = repositories.data?.find(
    ({ repository }) => repository.id === selectedRepositoryId,
  );

  const resolve = useMutation({
    mutationFn: (input: string) =>
      parentDeviceId === undefined
        ? backend.resolveSource(input, selectedRepositoryId)
        : backend.resolveSource(input, selectedRepositoryId, parentDeviceId),
    onSuccess: (resolution: SourceResolution) => {
      const facts = sourceFacts(resolution.source);
      setTitle(facts.title);
      setIntent(facts.body);
      if (resolution.source.kind === "github_issue") {
        setRepositoryId(resolution.matchedRepositoryId);
      }
    },
  });
  const resolution = resolve.data;
  const facts = resolution ? sourceFacts(resolution.source) : null;

  const parentOptions = useMemo(() => flattenForParentPicker(streams.data ?? []), [streams.data]);

  const switchMode = (next: Mode) => {
    setMode(next);
    setStartWork(false);
    resolve.reset();
    dispatch.reset();
    if (next === "idea") {
      setTitle("");
      setIntent("");
    }
  };

  const showForm = mode !== "issue" || resolution !== undefined;
  // A blank title takes the issue's title or the context's first line (and
  // later a generated one), or "Untitled stream" in a repository.
  const titleOptional = facts !== null || intent.trim() !== "" || selectedRepositoryId !== null;
  const canCreate =
    showForm && (createdId !== null || title.trim() !== "" || titleOptional) && !dispatch.isPending;

  const create = async () => {
    try {
      let streamId = createdId;
      if (streamId === null) {
        const outcome = await dispatch.mutateAsync({
          type: "create_stream",
          title,
          intent,
          repositoryId: selectedRepositoryId,
          parentId,
          source: resolution?.input ?? null,
          localCheckout: selectedRepository !== undefined && localCheckout,
          // Starting work builds, which an Issue never does.
          ...(startWork ? { kind: "delivery" as const } : {}),
        });
        if (outcome.type !== "stream_created") return;
        streamId = outcome.stream.id;
        setCreatedId(streamId);
      }
      if (createdId !== null || startWork) {
        await dispatch.mutateAsync({
          type:
            resolution?.source.kind === "github_issue" ? "start_issue_work" : "start_stream_work",
          streamId,
          provider: agent,
          model: choice.model,
          effort: choice.effort,
          ...(choice.approvalLevel === undefined ? {} : { approvalLevel: choice.approvalLevel }),
          rows: LAUNCH_ROWS,
          cols: LAUNCH_COLS,
        });
        rememberChoice(agent, choice);
      }
      // A new stream's next step is almost always a session.
      rememberTab(streamId, "sessions");
      onCreated(streamId);
    } catch {
      // The action error stays visible in the dialog, and a created stream can retry the start.
    }
  };

  const createError = dispatch.isError
    ? apiErrorOf(dispatch.error)
    : dispatch.isIdle
      ? (failed ?? null)
      : null;
  const unmatchedRepo =
    resolution?.matchedRepositoryId === null && resolution.source.kind === "github_issue"
      ? `${resolution.source.issue.repo.owner}/${resolution.source.issue.repo.name}`
      : null;
  const dismiss = () => {
    if (createdId === null) onClose();
    else onCreated(createdId);
  };

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title={defaults.parentId === null ? "New stream" : "New sub-stream"}
      onClose={dismiss}
      size="wide"
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={dismiss}>
            {createdId === null ? "Cancel" : "Open stream"}
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={!canCreate}
            onClick={() => void create()}
          >
            {dispatch.isPending ? "Working…" : createdId === null ? "Create stream" : "Retry start"}
          </Button>
        </>
      }
    >
      {mode === "handoff" && handoff && (
        <Box variant="sunken" className="gap-1">
          <Eyebrow as="p">Linear handoff · {handoff.identifier}</Eyebrow>
          <p className="text-[var(--text-muted)]">
            A snapshot supplied by Linear. MergeTray does not fetch or sync this issue.
          </p>
          {handoff.workDir && !matchedRepository && (
            <p className="text-[var(--text-muted)]">
              No repository matches {handoff.workDir}. Choose one below.
            </p>
          )}
        </Box>
      )}
      <SegmentedControl
        label="Stream source"
        size="large"
        value={mode === "handoff" ? "idea" : mode}
        onChange={switchMode}
        options={[
          { value: "idea", label: "Idea", icon: <LightbulbIcon /> },
          { value: "issue", label: "From an issue", icon: <IssueIcon /> },
        ]}
      />

      {mode === "issue" && (
        <IssueLookup
          reference={reference}
          onReferenceChange={setReference}
          placeholder="A GitHub issue link, owner/repo#123, or #123"
          lookup={resolve}
          onLookup={resolve.mutate}
          facts={facts}
        >
          {facts && (
            <>
              <p>
                <strong>{facts.reference}</strong> · {[facts.state, ...facts.context].join(" · ")}
                {facts.author !== null && ` · opened by ${facts.author}`}
              </p>
              <p className="text-[var(--text-muted)]">
                The issue is linked and its facts are kept as fetched. Title and context below start
                from the issue and are yours to edit.
              </p>
            </>
          )}
        </IssueLookup>
      )}

      {resolution && resolution.linkedStreams.length > 0 && (
        <Notice>
          <p>
            This issue is already linked to{" "}
            {resolution.linkedStreams.length === 1
              ? "a stream"
              : `${resolution.linkedStreams.length} streams`}
            . You can open one instead, or create another stream from it.
          </p>
          <ul className="linked-streams">
            {resolution.linkedStreams.map((linked) => (
              <li key={linked.stream.id}>
                <Button
                  variant="link"
                  onClick={() => {
                    onCreated(linked.stream.id);
                  }}
                >
                  {linked.stream.title}
                </Button>
              </li>
            ))}
          </ul>
        </Notice>
      )}

      {showForm && (
        <Form>
          <Field label="Title" optional={titleOptional}>
            <TextInput
              label="Title"
              value={title}
              autoFocus={mode === "idea"}
              placeholder="Leave blank for an AI title from the context"
              onChange={setTitle}
            />
          </Field>
          <Field label="Context" optional>
            <TextArea
              label="Context"
              rows={mode === "issue" ? 7 : 4}
              value={intent}
              placeholder="The outcome you want and why it matters."
              onChange={setIntent}
            />
          </Field>
          <FieldRow>
            <Field label="Repository">
              <Select
                label="Repository"
                size="large"
                fill
                value={selectedRepositoryId ?? NONE}
                onChange={(next) => {
                  setRepositoryId(next === NONE ? null : next);
                }}
                options={[
                  { value: NONE, label: "No repository (idea or cross-repository)" },
                  ...(repositories.data ?? []).map((view) => ({
                    value: view.repository.id,
                    label: repositoryLabel(view.repository),
                  })),
                ]}
              />
            </Field>
            <Field label="Inside">
              <Select
                label="Inside"
                size="large"
                fill
                value={parentId ?? NONE}
                onChange={(next) => {
                  const nextParentId = next === NONE ? null : next;
                  const previousParent =
                    parentId === null
                      ? undefined
                      : streams.data?.find((s) => s.stream.id === parentId);
                  const nextParent =
                    nextParentId === null
                      ? undefined
                      : streams.data?.find((s) => s.stream.id === nextParentId);
                  setParentId(nextParentId);
                  if (previousParent?.deviceId !== nextParent?.deviceId) {
                    setRepositoryId(nextParent?.stream.repositoryId ?? null);
                  }
                }}
                options={[
                  { value: NONE, label: "Top level" },
                  ...parentOptions.map((option) => ({
                    value: option.id,
                    label: `${"  ".repeat(option.depth)}${option.title}`,
                  })),
                ]}
              />
            </Field>
          </FieldRow>
          {selectedRepository && (
            <Checkbox
              checked={localCheckout}
              onChange={setLocalCheckout}
              label="Work in the local checkout"
              description={`${selectedRepository.repository.clonePath}, instead of a new worktree`}
            />
          )}
          <Checkbox checked={startWork} onChange={setStartWork} label="Start work immediately" />
          {(startWork || createdId !== null) && (
            <div className="flex flex-wrap items-center gap-2">
              <SessionOptions
                size="large"
                provider={agent}
                choice={choice}
                allowDefault
                {...(parentDeviceId === undefined ? {} : { deviceId: parentDeviceId })}
                onChange={setChoice}
                disabled={dispatch.isPending}
              />
            </div>
          )}
          {unmatchedRepo !== null && (
            <p className="text-[var(--text-muted)]">
              {unmatchedRepo} isn&apos;t added as a repository yet. Add it to give this stream a
              repository worktree later.
            </p>
          )}
        </Form>
      )}

      {createError && <ErrorNotice error={createError} />}
      {createdId !== null && createError && (
        <p className="text-[var(--text-muted)]">
          The stream was created. Retry starting work, or open it to start a session yourself.
        </p>
      )}
    </Modal>
  );
}

interface ParentOption {
  id: StreamId;
  title: string;
  depth: number;
}

function flattenForParentPicker(streams: StreamSummary[]): ParentOption[] {
  const groups = buildForest(streams, [], { includeInactive: true });
  const options: ParentOption[] = [];
  const walk = (node: StreamNode, depth: number) => {
    options.push({ id: node.summary.stream.id, title: node.summary.stream.title, depth });
    for (const child of node.children) walk(child, depth + 1);
  };
  for (const group of groups) for (const root of group.roots) walk(root, 0);
  return options;
}
