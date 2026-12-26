import { useMemo, useState } from "react";

import { apiErrorOf } from "../api";
import { useConnectedMachineRepositories, useDispatch } from "../api/queries";
import type { DeviceId } from "../bindings/DeviceId";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { StreamId } from "../bindings/StreamId";
import {
  buildRepositoryChoices,
  eligibleMachinesForRepository,
  findRepositoryKeyById,
  LOCAL_MACHINE_VALUE,
  resolveRepositoryOnDevice,
  resolveTargetDevice,
  type MachineRepositories,
} from "../lib/newStreamTarget";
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

const FALLBACK_MACHINES: readonly MachineRepositories[] = [
  { deviceId: undefined, name: "This Mac", repositories: [] },
];

export function QuickStreamDialog({ defaultRepositoryId, onClose, onCreated }: Props) {
  const connectedMachines = useConnectedMachineRepositories();
  const trust = useRepositoryAgentConfigPrompt();
  const [agent] = useState(() => rememberedAgent());
  const [choice, setChoice] = useState<SessionChoice>(() => rememberedChoice(agent));
  const [repoKey, setRepoKey] = useState<string | null | undefined>(undefined);
  const [preferredDeviceId, setPreferredDeviceId] = useState<DeviceId | undefined>(undefined);
  const [prompt, setPrompt] = useState("");
  const [createdId, setCreatedId] = useState<StreamId | null>(null);
  const machines = connectedMachines.data ?? FALLBACK_MACHINES;
  const choices = useMemo(() => buildRepositoryChoices(machines, null), [machines]);
  const selectedRepoKey =
    repoKey === undefined ? findRepositoryKeyById(choices, defaultRepositoryId) : repoKey;
  const eligibleMachines = useMemo(
    () => eligibleMachinesForRepository(machines, choices, selectedRepoKey, null),
    [machines, choices, selectedRepoKey],
  );
  const targetDeviceId = resolveTargetDevice(preferredDeviceId, eligibleMachines);
  const selectedRepository = resolveRepositoryOnDevice(choices, selectedRepoKey, targetDeviceId);
  const repositoryId = selectedRepository?.repository.id ?? null;
  const showMachinePicker = machines.length > 1;
  const onlyMachine = eligibleMachines.length === 1 ? eligibleMachines[0] : undefined;
  const machineHelp =
    selectedRepoKey !== null && onlyMachine !== undefined
      ? `Only ${onlyMachine.name} has this repository.`
      : undefined;
  const dispatch = useDispatch(
    undefined,
    targetDeviceId === undefined ? {} : { deviceId: targetDeviceId },
  );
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
              trust.request(selectedRepository, agent, () => void start());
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
          value={selectedRepoKey ?? ""}
          onChange={(value) => {
            setRepoKey(value === "" ? null : value);
          }}
          disabled={createdId !== null}
          options={[
            { value: "", label: "Choose a repository" },
            ...choices.map((entry) => ({
              value: entry.key,
              label: entry.label,
            })),
          ]}
        />
      </Field>
      {showMachinePicker && (
        <Field label="New stream on" {...(machineHelp === undefined ? {} : { help: machineHelp })}>
          <Select
            label="New stream on"
            fill
            size="large"
            value={targetDeviceId ?? LOCAL_MACHINE_VALUE}
            onChange={(value) => {
              setPreferredDeviceId(value === LOCAL_MACHINE_VALUE ? undefined : value);
            }}
            disabled={createdId !== null || eligibleMachines.length <= 1}
            options={eligibleMachines.map((machine) => ({
              value: machine.deviceId ?? LOCAL_MACHINE_VALUE,
              label: machine.name,
            }))}
          />
        </Field>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <SessionOptions
          size="large"
          provider={agent}
          choice={choice}
          allowDefault
          {...(targetDeviceId === undefined ? {} : { deviceId: targetDeviceId })}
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
