import type { DeviceId } from "../bindings/DeviceId";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import { repositoryLabel, repositoryWeaveKey } from "./repository";

/** Sentinel option value for this Mac in `<Select>` controls. */
export const LOCAL_MACHINE_VALUE = "__local__";

/** A machine that can host a new stream (this Mac or a connected remote host). */
export interface MachineOption {
  /** `undefined` for this Mac; the remote host's `DeviceId` otherwise. */
  deviceId: DeviceId | undefined;
  /** Display name ("This Mac" or the remote host's name). */
  name: string;
}

/** A machine together with the repositories currently registered on it. */
export interface MachineRepositories extends MachineOption {
  repositories: readonly RepositoryView[];
}

/** One machine's registration of a repository choice. */
export interface RepositoryRegistration {
  deviceId: DeviceId | undefined;
  deviceName: string;
  view: RepositoryView;
}

/** A repository option in a new-stream picker, woven across connected machines by GitHub identity. */
export interface RepositoryChoice {
  key: string;
  label: string;
  registrations: readonly RepositoryRegistration[];
}

/**
 * Builds repository choices across `machines` (or only `lockedDevice` for sub-streams).
 * Matching GitHub repositories weave into one choice; distinct non-GitHub clones with the
 * same folder name are disambiguated with their machine's name.
 */
export function buildRepositoryChoices(
  machines: readonly MachineRepositories[],
  lockedDevice: MachineOption | null,
): RepositoryChoice[] {
  const scoped =
    lockedDevice === null
      ? machines
      : machines.filter((machine) => machine.deviceId === lockedDevice.deviceId);
  const byKey = new Map<
    string,
    { key: string; label: string; registrations: RepositoryRegistration[] }
  >();
  for (const machine of scoped) {
    for (const view of machine.repositories) {
      const key = repositoryWeaveKey(view.repository);
      let entry = byKey.get(key);
      if (entry === undefined) {
        entry = { key, label: repositoryLabel(view.repository), registrations: [] };
        byKey.set(key, entry);
      }
      if (!entry.registrations.some((reg) => reg.deviceId === machine.deviceId)) {
        entry.registrations.push({
          deviceId: machine.deviceId,
          deviceName: machine.name,
          view,
        });
      }
    }
  }
  const choices = [...byKey.values()];
  const labelCounts = new Map<string, number>();
  for (const choice of choices) {
    labelCounts.set(choice.label, (labelCounts.get(choice.label) ?? 0) + 1);
  }
  return choices.map((choice) => {
    const first = choice.registrations[0];
    if ((labelCounts.get(choice.label) ?? 0) > 1 && first !== undefined) {
      return { ...choice, label: `${choice.label} (${first.deviceName})` };
    }
    return choice;
  });
}

/** Finds the woven choice key owning `repositoryId`, or `null`. */
export function findRepositoryKeyById(
  choices: readonly RepositoryChoice[],
  repositoryId: RepositoryId | null | undefined,
): string | null {
  if (repositoryId === null || repositoryId === undefined) return null;
  const match = choices.find((choice) =>
    choice.registrations.some((reg) => reg.view.repository.id === repositoryId),
  );
  return match?.key ?? null;
}

/**
 * Connected machines that can host a stream for `selectedRepoKey`.
 * Sub-streams stay locked to `lockedDevice`; "No repository" allows any connected machine.
 */
export function eligibleMachinesForRepository(
  machines: readonly MachineRepositories[],
  choices: readonly RepositoryChoice[],
  selectedRepoKey: string | null,
  lockedDevice: MachineOption | null,
): MachineOption[] {
  if (lockedDevice !== null) return [lockedDevice];
  if (selectedRepoKey === null) {
    return machines.map(({ deviceId, name }) => ({ deviceId, name }));
  }
  const choice = choices.find((entry) => entry.key === selectedRepoKey);
  if (choice === undefined) {
    return machines.map(({ deviceId, name }) => ({ deviceId, name }));
  }
  return choice.registrations.map(({ deviceId, deviceName }) => ({
    deviceId,
    name: deviceName,
  }));
}

/** Keeps `preferredDeviceId` if eligible, else defaults to This Mac when eligible, else first eligible. */
export function resolveTargetDevice(
  preferredDeviceId: DeviceId | undefined,
  eligible: readonly MachineOption[],
): DeviceId | undefined {
  if (eligible.some((machine) => machine.deviceId === preferredDeviceId)) {
    return preferredDeviceId;
  }
  if (eligible.some((machine) => machine.deviceId === undefined)) {
    return undefined;
  }
  return eligible[0]?.deviceId;
}

/** Resolves the selected repository's registration on `targetDeviceId`. */
export function resolveRepositoryOnDevice(
  choices: readonly RepositoryChoice[],
  selectedRepoKey: string | null,
  targetDeviceId: DeviceId | undefined,
): RepositoryView | undefined {
  if (selectedRepoKey === null) return undefined;
  const choice = choices.find((entry) => entry.key === selectedRepoKey);
  return choice?.registrations.find((reg) => reg.deviceId === targetDeviceId)?.view;
}
