import { DescriptionList } from "./DescriptionList";
import { BoxFootnote, Box } from "./Box";
import { useMutation } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { apiErrorOf, backend } from "../api";
import { useDeviceIdentity, useDispatch, useRemoteConnections } from "../api/queries";
import type { DeviceId } from "../bindings/DeviceId";
import type { RepositoryId } from "../bindings/RepositoryId";
import { repositoryFolderName } from "../lib/repository";
import { Modal } from "./Modal";
import { Button } from "./Button";
import { Field } from "./Field";
import { Select } from "./Select";
import { TextInput } from "./TextInput";
import { ErrorNotice } from "./ErrorNotice";
import { BranchIcon, FolderIcon } from "./Icons";

const LOCAL_DEVICE = "";

interface RegisterRepositoryDialogProps {
  initialPath?: string;
  /** When set, locks registration to this machine (e.g. from a remote stream). */
  deviceId?: DeviceId;
  onClose: () => void;
  onRegistered: (id: RepositoryId) => void;
}

export function RegisterRepositoryDialog({
  initialPath,
  deviceId: lockedDeviceId,
  onClose,
  onRegistered,
}: RegisterRepositoryDialogProps) {
  const localDevice = useDeviceIdentity().data;
  const connections = useRemoteConnections().data ?? [];
  const connectedHosts = connections.filter((conn) => conn.state.state === "connected");
  const [selectedDevice, setSelectedDevice] = useState<string>(lockedDeviceId ?? LOCAL_DEVICE);
  const targetDeviceId: DeviceId | undefined =
    lockedDeviceId ?? (selectedDevice === LOCAL_DEVICE ? undefined : selectedDevice);
  const isRemote = targetDeviceId !== undefined;
  const targetHostName = isRemote
    ? (connections.find((conn) => conn.deviceId === targetDeviceId)?.name ?? "the remote computer")
    : (localDevice?.name ?? "This computer");

  const [path, setPath] = useState(initialPath ?? "");
  const inspect = useMutation({
    mutationFn: ({ value, target }: { value: string; target: DeviceId | undefined }) =>
      target === undefined
        ? backend.inspectRepository(value)
        : backend.inspectRepository(value, target),
  });
  const dispatch = useDispatch(
    undefined,
    targetDeviceId === undefined ? {} : { deviceId: targetDeviceId },
  );
  const { mutate: runInspect } = inspect;
  const initialInspected = useRef(false);

  useEffect(() => {
    if (initialInspected.current) return;
    initialInspected.current = true;
    if (initialPath !== undefined && initialPath.trim() !== "") {
      runInspect({ value: initialPath, target: targetDeviceId });
    }
  }, [initialPath, runInspect, targetDeviceId]);

  const inspectPath = (value: string) => {
    setPath(value);
    dispatch.reset();
    if (value.trim() !== "") inspect.mutate({ value, target: targetDeviceId });
  };

  const choose = useMutation({
    mutationFn: () => backend.pickFolder(),
    onSuccess: (selected) => {
      if (selected !== null) inspectPath(selected);
    },
  });

  const inspection = inspect.variables?.target === targetDeviceId ? inspect.data : undefined;
  const register = () => {
    if (!inspection) return;
    dispatch.mutate(
      { type: "register_repository", path: inspection.path },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "repository_registered") onRegistered(outcome.repository.id);
        },
      },
    );
  };

  const deviceOptions = [
    {
      value: LOCAL_DEVICE,
      label: localDevice ? `${localDevice.name} (this computer)` : "This computer",
    },
    ...connectedHosts.map((conn) => ({ value: conn.deviceId, label: conn.name })),
  ];
  if (
    selectedDevice !== LOCAL_DEVICE &&
    !deviceOptions.some((option) => option.value === selectedDevice)
  ) {
    deviceOptions.push({ value: selectedDevice, label: targetHostName });
  }
  const showDevicePicker = lockedDeviceId === undefined && deviceOptions.length > 1;

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title="Add a repository"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={inspection?.existingRepositoryId !== null || dispatch.isPending}
            onClick={register}
          >
            Add repository
          </Button>
        </>
      }
    >
      <p className="text-[var(--text-muted)]">
        {isRemote
          ? `Enter the full path to an existing Git repository on ${targetHostName}. A remote is optional. Streams create new worktrees from its default branch.`
          : "Choose an existing Git repository. A remote is optional. Streams create new worktrees from its default branch."}
      </p>
      {showDevicePicker && (
        <Field label="Computer">
          <Select
            label="Computer"
            size="large"
            value={selectedDevice}
            options={deviceOptions}
            disabled={dispatch.isPending}
            onChange={(next) => {
              setSelectedDevice(next);
              inspect.reset();
              dispatch.reset();
              choose.reset();
            }}
          />
        </Field>
      )}
      <div className="row">
        <TextInput
          className="grow"
          mono
          autoFocus={initialPath === undefined}
          label="Repository folder"
          placeholder="/Users/you/code/repo"
          value={path}
          onChange={(value) => {
            setPath(value);
            inspect.reset();
          }}
          onSubmit={() => {
            inspectPath(path);
          }}
        />
        {!isRemote && (
          <Button
            variant="outline"
            size="large"
            iconLeft={<FolderIcon />}
            loading={choose.isPending}
            onClick={() => {
              choose.mutate();
            }}
          >
            Choose…
          </Button>
        )}
        {!inspection && !inspect.isPending && path.trim() !== "" && (
          <Button
            variant="outline"
            size="large"
            onClick={() => {
              inspectPath(path);
            }}
          >
            Check
          </Button>
        )}
      </div>

      {inspect.isPending && <p className="text-[var(--text-muted)]">Reading the repository…</p>}
      {!isRemote && choose.isError && <ErrorNotice error={apiErrorOf(choose.error)} />}
      {inspect.isError && <ErrorNotice error={apiErrorOf(inspect.error)} />}
      {inspection && (
        <Box>
          <DescriptionList density="compact">
            <dt>Repository</dt>
            <dd>
              {inspection.repo ? (
                <strong>{`${inspection.repo.owner}/${inspection.repo.name}`}</strong>
              ) : (
                <>
                  <strong>{repositoryFolderName(inspection.path)}</strong>{" "}
                  <span className="text-[var(--text-muted)]">
                    ({inspection.hasOriginRemote ? "non-GitHub remote" : "no origin remote"})
                  </span>
                </>
              )}
            </dd>
            <dt>Default branch</dt>
            <dd>
              <BranchIcon /> {inspection.defaultBranch}{" "}
              <span className="text-[var(--text-muted)]">
                (
                {inspection.defaultBranchSource === "origin_head"
                  ? "from origin/HEAD"
                  : inspection.defaultBranchSource === "github"
                    ? "from GitHub"
                    : "from local HEAD"}
                )
              </span>
            </dd>
            <dt>Folder</dt>
            <dd className="mono">{inspection.path}</dd>
          </DescriptionList>
          {inspection.existingRepositoryId !== null && (
            <BoxFootnote>This repository is already added.</BoxFootnote>
          )}
        </Box>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
