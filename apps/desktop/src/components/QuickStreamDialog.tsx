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
  type MachineOption,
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

interface RepoSelection {
  key: string | null;
  label?: string;
}

interface CreatedStream {
  id: StreamId;
  deviceId: DeviceId | undefined;
  deviceName: string;
}

export function QuickStreamDialog({ defaultRepositoryId, onClose, onCreated }: Props) {
  const connectedMachines = useConnectedMachineRepositories();
  const trust = useRepositoryAgentConfigPrompt();
  const [agent] = useState(() => rememberedAgent());
  const [choice, setChoice] = useState<SessionChoice>(() => rememberedChoice(agent));
  const [repoSelection, setRepoSelection] = useState<RepoSelection | undefined>(undefined);
  const [chosenMachine, setChosenMachine] = useState<MachineOption | null>(null);
  const [prompt, setPrompt] = useState("");
  const [created, setCreated] = useState<CreatedStream | null>(null);
  const machines = connectedMachines.data ?? FALLBACK_MACHINES;
  const choices = useMemo(() => buildRepositoryChoices(machines, null), [machines]);
  const selectedRepoKey =
    repoSelection === undefined
      ? findRepositoryKeyById(choices, defaultRepositoryId)
      : repoSelection.key;
  const selectedRepoUnavailable =
    created === null &&
    repoSelection !== undefined &&
    repoSelection.key !== null &&
    !choices.some((entry) => entry.key === repoSelection.key);
  const eligibleMachines = useMemo(
    () => eligibleMachinesForRepository(machines, choices, selectedRepoKey, null),
    [machines, choices, selectedRepoKey],
  );
  const chosenMachineUnavailable =
    created === null &&
    chosenMachine !== null &&
    !eligibleMachines.some((machine) => machine.deviceId === chosenMachine.deviceId);
  const targetDeviceId = chosenMachineUnavailable
    ? chosenMachine.deviceId
    : resolveTargetDevice(chosenMachine?.deviceId, eligibleMachines);
  const targetMachineName = chosenMachineUnavailable
    ? chosenMachine.name
    : (eligibleMachines.find((machine) => machine.deviceId === targetDeviceId)?.name ?? "This Mac");
  const activeDeviceId = created !== null ? created.deviceId : targetDeviceId;
  const selectedRepository = resolveRepositoryOnDevice(choices, selectedRepoKey, targetDeviceId);
  const repositoryId = selectedRepository?.repository.id ?? null;
  const showMachinePicker =
    machines.length > 1 || chosenMachine !== null || created?.deviceId !== undefined;
  const onlyMachine = eligibleMachines.length === 1 ? eligibleMachines[0] : undefined;
  const machineError = chosenMachineUnavailable
    ? `${chosenMachine.name} is no longer available. Choose another machine or wait for it to reconnect.`
    : undefined;
  const machineHelp =
    machineError !== undefined
      ? undefined
      : selectedRepoKey !== null && onlyMachine !== undefined && !selectedRepoUnavailable
        ? `Only ${onlyMachine.name} has this repository.`
        : undefined;
  const repoError = selectedRepoUnavailable
    ? "This repository is no longer available. Choose another repository."
    : undefined;
  const dispatch = useDispatch(
    undefined,
    activeDeviceId === undefined ? {} : { deviceId: activeDeviceId },
  );
  const intent = prompt.trim();
  const canSubmit =
    !dispatch.isPending &&
    (created !== null ||
      (!selectedRepoUnavailable &&
        !chosenMachineUnavailable &&
        repositoryId !== null &&
        intent !== ""));
  // Closing after the stream exists opens it instead of discarding it.
  const close =
    created === null
      ? onClose
      : () => {
          onCreated(created.id);
        };

  const start = async () => {
    if (
      created === null &&
      (selectedRepoUnavailable ||
        chosenMachineUnavailable ||
        repositoryId === null ||
        intent === "")
    ) {
      return;
    }
    try {
      let streamId = created?.id ?? null;
      if (streamId === null) {
        if (repositoryId === null) return;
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
        setCreated({
          id: streamId,
          deviceId: targetDeviceId,
          deviceName: targetMachineName,
        });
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
            {created === null ? "Cancel" : "Open stream"}
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={!canSubmit}
            onClick={() => {
              if (created !== null) void start();
              else trust.request(selectedRepository, agent, () => void start());
            }}
          >
            {dispatch.isPending ? "Starting…" : created === null ? "Start" : "Retry start"}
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
          disabled={created !== null}
          placeholder="Describe the work…"
        />
      </Field>
      <Field label="Repository" {...(repoError === undefined ? {} : { error: repoError })}>
        <Select
          label="Repository"
          fill
          size="large"
          value={selectedRepoKey ?? ""}
          valueLabel={
            selectedRepoUnavailable
              ? (repoSelection.label ?? repoSelection.key ?? undefined)
              : undefined
          }
          onChange={(value) => {
            const nextKey = value === "" ? null : value;
            const match =
              nextKey === null ? undefined : choices.find((entry) => entry.key === nextKey);
            setRepoSelection(
              match !== undefined ? { key: nextKey, label: match.label } : { key: nextKey },
            );
            if (chosenMachine !== null) {
              const nextEligible = eligibleMachinesForRepository(machines, choices, nextKey, null);
              if (!nextEligible.some((machine) => machine.deviceId === chosenMachine.deviceId)) {
                setChosenMachine(null);
              }
            }
          }}
          disabled={created !== null}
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
        <Field
          label="New stream on"
          {...(machineHelp === undefined ? {} : { help: machineHelp })}
          {...(machineError === undefined ? {} : { error: machineError })}
        >
          <Select
            label="New stream on"
            fill
            size="large"
            value={activeDeviceId ?? LOCAL_MACHINE_VALUE}
            valueLabel={
              created !== null
                ? created.deviceName
                : chosenMachineUnavailable
                  ? chosenMachine.name
                  : undefined
            }
            onChange={(value) => {
              const picked = eligibleMachines.find(
                (machine) => (machine.deviceId ?? LOCAL_MACHINE_VALUE) === value,
              );
              setChosenMachine(picked ?? null);
            }}
            disabled={
              created !== null || (!chosenMachineUnavailable && eligibleMachines.length <= 1)
            }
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
          {...(activeDeviceId === undefined ? {} : { deviceId: activeDeviceId })}
          onChange={setChoice}
          disabled={dispatch.isPending}
        />
      </div>
      {connectedMachines.isError && <ErrorNotice error={apiErrorOf(connectedMachines.error)} />}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {created !== null && dispatch.isError && (
        <p>The stream was created. Retry starting the session or open it.</p>
      )}
    </Modal>
  );
}
