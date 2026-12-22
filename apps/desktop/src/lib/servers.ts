import type { RepositoryServer } from "../bindings/RepositoryServer";
import type { ServerId } from "../bindings/ServerId";
import type { ServerPreview } from "../bindings/ServerPreview";
import type { ServerSpec } from "../bindings/ServerSpec";
import { forgetStored, readStored, writeStored } from "./storage";

/**
 * Where the address the person chose for a server's page in a stream is
 * remembered. A stream used to remember one address for its one preview; the
 * first time its first server's key is asked for, that address moves to it,
 * since the first server is the one that preview became.
 */
export function rememberedAddressKey(
  streamId: string,
  serverId: ServerId,
  firstServerId: ServerId | undefined,
): string {
  const key = `mergetray.preview-url.${streamId}.${serverId}`;
  if (serverId === firstServerId) {
    const legacy = `mergetray.preview-url.${streamId}`;
    const address = readStored(legacy);
    if (address !== null) {
      if (readStored(key) === null) writeStored(key, address);
      forgetStored(legacy);
    }
  }
  return key;
}

/**
 * The server Design shows: the one chosen last while it's still listed, else
 * the first one running, else the first one.
 */
export function selectedServer(
  servers: readonly ServerPreview[],
  remembered: string | null,
): ServerPreview | undefined {
  return (
    servers.find((preview) => preview.server.id === remembered) ??
    servers.find((preview) => preview.state.state === "running") ??
    servers[0]
  );
}

/** A server as it's being edited in repository settings. */
export interface ServerDraft {
  /** Stable while editing, for list keys. */
  key: string;
  id: ServerId | null;
  name: string;
  command: string;
  teardownCommand: string;
  url: string;
}

let nextKey = 0;

export function emptyDraft(): ServerDraft {
  nextKey += 1;
  return {
    key: `new-${String(nextKey)}`,
    id: null,
    name: "",
    command: "",
    teardownCommand: "",
    url: "",
  };
}

export function draftsFor(servers: readonly RepositoryServer[]): ServerDraft[] {
  return servers.map((server) => ({ key: server.id, ...server }));
}

export function specsFrom(drafts: readonly ServerDraft[]): ServerSpec[] {
  return drafts.map(({ id, name, command, teardownCommand, url }) => ({
    id,
    name,
    command,
    teardownCommand,
    url,
  }));
}

export function draftsChanged(
  drafts: readonly ServerDraft[],
  servers: readonly RepositoryServer[],
): boolean {
  return (
    drafts.length !== servers.length ||
    drafts.some((draft, index) => {
      const saved = servers[index];
      if (!saved) return true;
      return (
        draft.id !== saved.id ||
        draft.name !== saved.name ||
        draft.command !== saved.command ||
        draft.teardownCommand !== saved.teardownCommand ||
        draft.url !== saved.url
      );
    })
  );
}
