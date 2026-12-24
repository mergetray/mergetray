import { repositoryLabel } from "../lib/repository";
import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useRepositories } from "../api/queries";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { StreamId } from "../bindings/StreamId";
import { rememberTab } from "../lib/streamTabs";
import { SessionOptions } from "./ApprovalPicker";
import type { SessionChoice } from "./useSessionDraft";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { Modal } from "./Modal";
import { Select } from "./Select";
import { rememberedAgent, rememberedChoice, rememberChoice } from "./SessionsPanel";
import { TextArea } from "./TextArea";
import { useRepositoryAgentConfigPrompt } from "./RepositoryAgentConfigDialog";

interface Props {
  defaultRepositoryId: RepositoryId | null;
  onClose: () => void;
  onCreated: (id: StreamId) => void;
}

export function QuickStreamDialog({ defaultRepositoryId, onClose, onCreated }: Props) {
  const repositories = useRepositories();
  const trust = useRepositoryAgentConfigPrompt();
  const dispatch = useDispatch();
  const [agent] = useState(() => rememberedAgent());
  const [choice, setChoice] = useState<SessionChoice>(() => rememberedChoice(agent));
  const [repositoryId, setRepositoryId] = useState<RepositoryId | null>(defaultRepositoryId);
  const [prompt, setPrompt] = useState("");
  const [createdId, setCreatedId] = useState<StreamId | null>(null);
  const intent = prompt.trim();
  // Closing after the stream exists opens it instead of discarding it.
  const close =
    createdId === null
      ? onClose
      : () => {
          onCreated(createdId);
        };

  const start = async () => {
    if (repositoryId === null || intent === "") return;
    try {
      let streamId = createdId;
      if (streamId === null) {
        const outcome = await dispatch.mutateAsync({
          type: "create_stream",
          title: "",
          intent,
          repositoryId,
          parentId: null,
          source: null,
          localCheckout: false,
          // A quick stream starts working on the prompt right away.
          kind: "delivery",
        });
        if (outcome.type !== "stream_created") return;
        streamId = outcome.stream.id;
        setCreatedId(streamId);
      }
      await dispatch.mutateAsync({
        type: "start_session",
        executionPolicy: { kind: "ordinary" },
        provider: agent,
        streamId,
        prompt,
        files: [],
        model: choice.model,
        effort: choice.effort,
        ...(choice.approvalLevel === undefined ? {} : { approvalLevel: choice.approvalLevel }),
      });
      rememberChoice(agent, choice);
      rememberTab(streamId, "sessions");
      onCreated(streamId);
    } catch {
      // The action error stays visible, and a created stream can retry its session start.
    }
  };

  if (trust.dialog) return trust.dialog;

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title="Quick stream"
      onClose={close}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={close}>
            {createdId === null ? "Cancel" : "Open stream"}
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={dispatch.isPending || repositoryId === null || intent === ""}
            onClick={() => {
              const repository = repositories.data?.find(
                (view) => view.repository.id === repositoryId,
              );
              trust.request(repository, agent, () => void start());
            }}
          >
            {dispatch.isPending ? "Starting…" : createdId === null ? "Start" : "Retry start"}
          </Button>
        </>
      }
    >
      <Field label="What do you want to do?" required>
        <TextArea
          label="What do you want to do?"
          value={prompt}
          onChange={setPrompt}
          rows={5}
          autoFocus
          disabled={createdId !== null}
          placeholder="Describe the work…"
        />
      </Field>
      <Field label="Repository">
        <Select
          label="Repository"
          fill
          size="large"
          value={repositoryId ?? ""}
          onChange={(value) => {
            setRepositoryId(value === "" ? null : value);
          }}
          disabled={createdId !== null}
          options={[
            { value: "", label: "Choose a repository" },
            ...(repositories.data ?? []).map(({ repository }) => ({
              value: repository.id,
              label: repositoryLabel(repository),
            })),
          ]}
        />
      </Field>
      <div className="flex flex-wrap items-center gap-2">
        <SessionOptions
          size="large"
          provider={agent}
          choice={choice}
          allowDefault
          onChange={setChoice}
          disabled={dispatch.isPending}
        />
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {createdId !== null && dispatch.isError && (
        <p>The stream was created. Retry starting the session or open it.</p>
      )}
    </Modal>
  );
}
