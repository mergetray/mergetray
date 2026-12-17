import { expect, it } from "vitest";

import type { Settings } from "../bindings/Settings";
import { applyAgentPreference, withAgentPreferences } from "./agentPreference";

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
