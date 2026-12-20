import type { SetupStatus } from "../bindings/SetupStatus";
import type { ToolPaths } from "../bindings/ToolPaths";
import { AGENTS, type Agent } from "./sessionProviders";
import { readStored, writeStored } from "./storage";

/** Which agents a dev build pretends are installed, to preview first-run setup. */
export type AgentSpoof = "real" | "none" | Agent["command"] | "both";

const SPOOF_KEY = "mergetray.dev.agentSpoof";

export const AGENT_SPOOFS: readonly { value: AgentSpoof; label: string }[] = [
  { value: "real", label: "Real" },
  { value: "none", label: "None" },
  ...AGENTS.map(({ command, name }) => ({ value: command, label: name })),
  { value: "both", label: "Both" },
];

export function storedSpoof(): AgentSpoof {
  const stored = readStored(SPOOF_KEY);
  return AGENT_SPOOFS.find((spoof) => spoof.value === stored)?.value ?? "real";
}

export function storeSpoof(spoof: AgentSpoof) {
  writeStored(SPOOF_KEY, spoof);
}

/** The tools with each agent found or missing as `spoof` says; "both" is Codex and Claude Code. */
export function spoofTools(tools: ToolPaths, spoof: AgentSpoof): ToolPaths {
  if (spoof === "real") return tools;
  const result = { ...tools };
  for (const { command } of AGENTS) {
    const installed =
      spoof === command || (spoof === "both" && (command === "codex" || command === "claude"));
    result[command] = installed ? (tools[command] ?? `/spoofed/${command}`) : null;
  }
  return result;
}

/** Applies the dev-mode agent spoof to live onboarding `SetupStatus`. */
export function spoofSetupStatus(status: SetupStatus, spoof: AgentSpoof): SetupStatus {
  if (spoof === "real") return status;
  const result: SetupStatus = { ...status };
  for (const { command } of AGENTS) {
    const installed =
      spoof === command || (spoof === "both" && (command === "codex" || command === "claude"));
    result[command] = installed
      ? {
          path: status[command].path ?? `/spoofed/${command}`,
          auth: status[command].auth ?? "signed_in",
        }
      : { path: null, auth: null };
  }
  return result;
}
