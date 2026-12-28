import type { OpenTarget } from "../bindings/OpenTarget";
import type { OverviewMode as TargetOverviewMode } from "../bindings/OverviewMode";
import type { SessionId } from "../bindings/SessionId";
import type { SettingsSection } from "../bindings/SettingsSection";
import type { StreamId } from "../bindings/StreamId";
import type { StreamTab } from "../bindings/StreamTab";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { OverviewMode } from "./overview";
import type { AutomateTab } from "./workflow/automate";

/** Where links, notifications, the menu, and the Oracle take the window. */
export type OpenedView =
  | {
      kind: "stream";
      id: StreamId;
      tab: StreamTab | null;
      sessionId: SessionId | null;
      file?: string;
    }
  | { kind: "home"; mode?: OverviewMode }
  | { kind: "metrics" }
  | { kind: "automations"; tab?: AutomateTab }
  | { kind: "workflow"; id: WorkflowId }
  | { kind: "settings"; tab: Exclude<SettingsSection, "triggers" | "completed"> };

const OVERVIEW: Record<TargetOverviewMode, OverviewMode> = {
  inbox: "inbox",
  "pull-requests": "pr",
  team: "team",
  snoozed: "snoozed",
  done: "done",
};

export function openedView(target: OpenTarget): OpenedView {
  switch (target.kind) {
    case "stream":
      return {
        kind: "stream",
        id: target.streamId,
        tab: target.tab,
        sessionId: target.sessionId,
        ...(target.file === undefined ? {} : { file: target.file }),
      };
    case "overview": {
      const mode = target.mode === null ? "inbox" : OVERVIEW[target.mode];
      return mode === "inbox" ? { kind: "home" } : { kind: "home", mode };
    }
    case "metrics":
      return { kind: "metrics" };
    case "automations":
      // Triggers live with shared nodes.
      return target.tab === null
        ? { kind: "automations" }
        : { kind: "automations", tab: target.tab === "triggers" ? "nodes" : target.tab };
    case "workflow":
      return { kind: "workflow", id: target.workflowId };
    case "settings":
      // Triggers moved to Automations, and completed streams to the Overview.
      if (target.section === "triggers") return { kind: "automations", tab: "nodes" };
      if (target.section === "completed") return { kind: "home", mode: "done" };
      return { kind: "settings", tab: target.section ?? "general" };
  }
}
