// @vitest-environment happy-dom
import { beforeEach, expect, it } from "vitest";

import type { AgentTools } from "../bindings/AgentTools";
import type { Settings } from "../bindings/Settings";
import {
  applyAgentPreference,
  initialDefaultAgent,
  isAgentReady,
  rememberAgent,
  withAgentPreferences,
  type AgentSetupTools,
} from "./agentPreference";

beforeEach(() => {
  localStorage.clear();
});

const noAgents: AgentTools = { codex: null, claude: null, pi: null, agy: null };
const noSetupAgents: AgentSetupTools = {
  codex: { path: null, auth: null },
  claude: { path: null, auth: null },
  pi: { path: null, auth: null },
  agy: { path: null, auth: null },
};

const baseSettings: Settings = {
  defaultAgent: null,
  theme: "system",
  colorVision: "standard",
  notificationsEnabled: true,
  notificationSound: true,
  notifyWhenFocused: false,
  activitySnoozeDays: 7,
  snoozeMorningHour: 8,
  automaticStepLimit: 2,
  allowCrossStreamReadsMcp: false,
  allowCrossStreamOrchestrationMcp: false,
  allowWorkflowRunsMcp: false,
  allowWorkflowConfigurationMcp: false,
  allowAutomaticFullAccess: false,
  alphaFeatures: [],
  launchTelemetry: "enabled",
  updateChannel: "stable",
  hiddenModels: [],
  modelSelections: [],
  approvalLevels: [],
  sessionReuse: [],
  workflowClassifier: null,
  oracle: null,
};

it("sets, updates, clears, and preserves per-agent approval level preferences", () => {
  const full = applyAgentPreference(baseSettings, {
    type: "approval_level",
    provider: "antigravity",
    level: "antigravity_full_access",
  });
  expect(full.approvalLevels).toEqual([
    { provider: "antigravity", level: "antigravity_full_access" },
  ]);

  const updated = applyAgentPreference(full, {
    type: "approval_level",
    provider: "antigravity",
    level: "antigravity_auto",
  });
  expect(updated.approvalLevels).toEqual([{ provider: "antigravity", level: "antigravity_auto" }]);

  const merged = withAgentPreferences(updated, { ...baseSettings, theme: "dark" });
  expect(merged.theme).toBe("dark");
  expect(merged.approvalLevels).toEqual([{ provider: "antigravity", level: "antigravity_auto" }]);

  const cleared = applyAgentPreference(updated, {
    type: "approval_level",
    provider: "antigravity",
    level: null,
  });
  expect(cleared.approvalLevels).toEqual([]);
});

it("picks a newly installed agent when no default is saved, ignoring uninstalled remembered choices", () => {
  expect(initialDefaultAgent(noAgents)).toBeNull();
  expect(initialDefaultAgent({ ...noAgents, claude: "/usr/local/bin/claude" })).toBe("claude_code");
  expect(initialDefaultAgent({ ...noAgents, pi: "/usr/local/bin/pi" })).toBe("pi");
  expect(initialDefaultAgent({ ...noAgents, agy: "/usr/local/bin/agy" })).toBe("antigravity");

  rememberAgent("pi");
  expect(
    initialDefaultAgent({
      ...noAgents,
      codex: "/usr/local/bin/codex",
      pi: "/usr/local/bin/pi",
    }),
  ).toBe("pi");

  rememberAgent("codex");
  expect(initialDefaultAgent({ ...noAgents, claude: "/usr/local/bin/claude" })).toBe("claude_code");
});

it("prefers ready/signed-in installed agents over signed-out ones", () => {
  expect(isAgentReady({ path: null, auth: null })).toBe(false);
  expect(isAgentReady({ path: "/usr/local/bin/codex", auth: "signed_out" })).toBe(false);
  expect(isAgentReady({ path: "/usr/local/bin/codex", auth: "unknown" })).toBe(true);
  expect(isAgentReady({ path: "/usr/local/bin/codex", auth: "signed_in" })).toBe(true);

  expect(initialDefaultAgent(noSetupAgents)).toBeNull();

  // Signed-in agent beats earlier signed-out agent.
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      codex: { path: "/usr/local/bin/codex", auth: "signed_out" },
      claude: { path: "/usr/local/bin/claude", auth: "signed_in" },
    }),
  ).toBe("claude_code");

  // Unknown-auth (ready) agent beats earlier signed-out agent.
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      codex: { path: "/usr/local/bin/codex", auth: "signed_out" },
      pi: { path: "/usr/local/bin/pi", auth: "unknown" },
    }),
  ).toBe("pi");

  // Confirmed signed-in agent beats unknown-auth agent.
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      codex: { path: "/usr/local/bin/codex", auth: "unknown" },
      agy: { path: "/usr/local/bin/agy", auth: "signed_in" },
    }),
  ).toBe("antigravity");

  // Signed-in agent beats a remembered signed-out agent.
  rememberAgent("codex");
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      codex: { path: "/usr/local/bin/codex", auth: "signed_out" },
      claude: { path: "/usr/local/bin/claude", auth: "signed_in" },
    }),
  ).toBe("claude_code");

  // Within the same readiness tier, remembered agent still wins.
  rememberAgent("pi");
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      codex: { path: "/usr/local/bin/codex", auth: "signed_in" },
      pi: { path: "/usr/local/bin/pi", auth: "signed_in" },
    }),
  ).toBe("pi");

  // Falls back to an installed signed-out agent when none are ready.
  localStorage.clear();
  expect(
    initialDefaultAgent({
      ...noSetupAgents,
      claude: { path: "/usr/local/bin/claude", auth: "signed_out" },
    }),
  ).toBe("claude_code");
});
