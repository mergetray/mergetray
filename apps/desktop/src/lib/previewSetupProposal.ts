import type { JsonValue } from "../bindings/serde_json/JsonValue";

export interface ProposedServer {
  name: string;
  command: string;
  teardownCommand: string;
}

/** What a preview setup approval would save, read from its `configuration`. */
export type PreviewSetupProposal =
  | {
      kind: "servers";
      repository: string;
      servers: ProposedServer[];
      previousServers: ProposedServer[];
    }
  | { kind: "unavailable"; repository: string; reason: string };

type JsonObject = Record<string, JsonValue>;

function objectOf(value: JsonValue | undefined): JsonObject | null {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value : null;
}

function serversOf(value: JsonValue | undefined): ProposedServer[] | null {
  if (!Array.isArray(value)) return null;
  const servers: ProposedServer[] = [];
  for (const entry of value) {
    const server = objectOf(entry);
    const name = server?.["name"];
    const command = server?.["command"];
    const teardownCommand = server?.["teardownCommand"] ?? "";
    if (
      typeof name !== "string" ||
      typeof command !== "string" ||
      typeof teardownCommand !== "string"
    )
      return null;
    servers.push({ name, command, teardownCommand });
  }
  return servers;
}

/**
 * The core's preview setup approvals carry the repository and either the
 * servers to save (with the ones they replace) or why there's no preview.
 * Anything else, such as a workflow change, is null.
 */
export function previewSetupProposal(configuration: JsonValue | null): PreviewSetupProposal | null {
  const config = objectOf(configuration ?? undefined);
  const repository = config?.["repository"];
  if (!config || typeof repository !== "string") return null;
  const reason = config["unavailableReason"];
  if (typeof reason === "string") return { kind: "unavailable", repository, reason };
  const servers = serversOf(config["servers"]);
  if (!servers) return null;
  return {
    kind: "servers",
    repository,
    servers,
    previousServers: serversOf(config["previousServers"]) ?? [],
  };
}
