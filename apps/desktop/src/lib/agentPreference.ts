import type { AgentPreference } from "../bindings/AgentPreference";
import type { AgentTools } from "../bindings/AgentTools";
import type { ApprovalLevel } from "../bindings/ApprovalLevel";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import type { ToolPaths } from "../bindings/ToolPaths";
import type { ToolSetupStatus } from "../bindings/ToolSetupStatus";
import { AGENTS, SESSION_PROVIDERS } from "./sessionProviders";
import { readStored, writeStored } from "./storage";

export type AgentSetupTools = Record<keyof AgentTools, ToolSetupStatus>;

/** Whether an agent is installed and not known to be signed out. */
export function isAgentReady(tool: ToolSetupStatus): boolean {
  return tool.path !== null && tool.auth !== "signed_out";
}

const AGENT_KEY = "mergetray.newSessionAgent";

export function applyAgentPreference(settings: Settings, preference: AgentPreference): Settings {
  const { provider } = preference;
  if (preference.type === "default_agent") return { ...settings, defaultAgent: provider };
  if (preference.type === "approval_level") {
    const { level } = preference;
    return {
      ...settings,
      approvalLevels: [
        ...settings.approvalLevels.filter((entry) => entry.provider !== provider),
        ...(level === null ? [] : [{ provider, level }]),
      ],
    };
  }

  const { models } = preference;
  return {
    ...settings,
    hiddenModels: settings.hiddenModels.filter((entry) => entry.provider !== provider),
    modelSelections: [
      ...settings.modelSelections.filter((entry) => entry.provider !== provider),
      ...(models === null ? [] : [{ provider, models }]),
    ],
  };
}

/** The person's saved default approval level for `provider`, if any. */
export function configuredApproval(
  settings: Settings | undefined,
  provider: SessionProvider,
): ApprovalLevel | undefined {
  return settings?.approvalLevels.find((entry) => entry.provider === provider)?.level;
}

/** `next`, keeping the agent fields from `current`: `set_settings` leaves them alone. */
export function withAgentPreferences(current: Settings, next: Settings): Settings {
  return {
    ...next,
    defaultAgent: current.defaultAgent,
    hiddenModels: current.hiddenModels,
    modelSelections: current.modelSelections,
    approvalLevels: current.approvalLevels,
  };
}

/** Where `agent` is installed, or null. */
export function agentPath(tools: AgentTools, agent: SessionProvider): string | null {
  return tools[SESSION_PROVIDERS[agent].command];
}

export function rememberedAgent(tools?: AgentTools): SessionProvider {
  const stored = readStored(AGENT_KEY);
  const agent = AGENTS.find(({ id }) => id === stored)?.id;
  if (agent) return agent;
  return (tools && AGENTS.find(({ command }) => tools[command] !== null)?.id) ?? "codex";
}

export function rememberAgent(agent: SessionProvider) {
  writeStored(AGENT_KEY, agent);
}

/** The startup tools, with each agent where it is now. */
export function withAgents(tools: ToolPaths, agents: AgentTools): ToolPaths {
  return { ...tools, ...agents };
}

function toolSetupStatus(value: string | null | ToolSetupStatus): ToolSetupStatus {
  return typeof value === "string" || value === null ? { path: value, auth: null } : value;
}

function pickCandidate(
  candidates: readonly SessionProvider[],
  remembered: SessionProvider | undefined,
): SessionProvider | null {
  if (remembered !== undefined && candidates.includes(remembered)) return remembered;
  return candidates[0] ?? null;
}

/**
 * Pick an installed agent when no default is saved yet, preferring signed-in
 * agents, then other ready agents (auth unknown), then installed signed-out
 * agents. Within the same tier, keep a remembered choice if it qualifies.
 */
export function initialDefaultAgent(tools: AgentSetupTools | AgentTools): SessionProvider | null {
  const stored = readStored(AGENT_KEY);
  const remembered = AGENTS.find(({ id }) => id === stored)?.id;
  const installed = AGENTS.map((agent) => ({
    id: agent.id,
    status: toolSetupStatus(tools[agent.command]),
  })).filter(({ status }) => status.path !== null);

  return (
    pickCandidate(
      installed.filter(({ status }) => status.auth === "signed_in").map(({ id }) => id),
      remembered,
    ) ??
    pickCandidate(
      installed.filter(({ status }) => isAgentReady(status)).map(({ id }) => id),
      remembered,
    ) ??
    pickCandidate(
      installed.map(({ id }) => id),
      remembered,
    )
  );
}
