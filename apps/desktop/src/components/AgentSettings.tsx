import { useRef, useState } from "react";
import { apiErrorOf, backend } from "../api";
import { useDispatch, useSettings } from "../api/queries";
import type { AgentPreference } from "../bindings/AgentPreference";
import type { Settings } from "../bindings/Settings";
import type { ToolPaths } from "../bindings/ToolPaths";
import { agentPath, applyAgentPreference, configuredApproval } from "../lib/agentPreference";
import { defaultApproval } from "../lib/approvalPreference";
import { useSetupTools } from "../lib/useSetupTools";
import { ApprovalPicker } from "./ApprovalPicker";
import { Box } from "./Box";
import { SettingsGroup } from "./SettingsGroup";
import { Button } from "./Button";
import { Disclosure } from "./Disclosure";
import { ErrorNotice } from "./ErrorNotice";
import { ModelPicker } from "./ModelPicker";
import { ModelVisibilitySettings } from "./ModelVisibilitySettings";
import { Select } from "./Select";
import { SessionBehaviorSettings } from "./SessionBehaviorSettings";
import { Switch } from "./Switch";
import { AGENTS } from "../lib/sessionProviders";

/** The Agents tab: which agents are installed, the default, and their models. */
export function AgentSettings() {
  const query = useSettings();
  const { tools, error, refetch } = useSetupTools();
  const save = useDispatch();
  const [agentDraft, setAgentDraft] = useState<Settings | null>(null);
  const pendingAgentSaves = useRef(0);
  const saveAgentPreference = useDispatch(undefined, {
    quiet: true,
    optimistic: false,
    scope: { id: "agent-preferences" },
    onSettled: () => {
      pendingAgentSaves.current -= 1;
      if (pendingAgentSaves.current === 0) {
        setAgentDraft(null);
      }
    },
  });
  const settings = query.data;
  const busy = save.isPending || agentDraft !== null;
  const change = (next: Settings) => {
    save.mutate({ type: "set_settings", settings: next });
  };

  return (
    <div className="settings-panel">
      {query.isError && <ErrorNotice error={apiErrorOf(query.error)} />}
      {error !== null && <ErrorNotice error={apiErrorOf(error)} />}
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      {saveAgentPreference.isError && <ErrorNotice error={apiErrorOf(saveAgentPreference.error)} />}
      {settings && tools && (
        <>
          <SettingsGroup
            id="agents-heading"
            title="Coding agents"
            description="Agents run your sessions and automations. You need one. MergeTray finds the agents installed on this Mac."
          >
            <AgentList
              tools={tools}
              settings={agentDraft ?? settings}
              disabled={save.isPending}
              onCheck={refetch}
              onChange={(preference) => {
                setAgentDraft((draft) => applyAgentPreference(draft ?? settings, preference));
                pendingAgentSaves.current += 1;
                saveAgentPreference.mutate({ type: "set_agent_preference", preference });
              }}
            />
          </SettingsGroup>
          <WorkflowModelSettings
            tools={tools}
            settings={settings}
            disabled={busy}
            onChange={change}
          />
          <SettingsGroup
            id="automatic-heading"
            title="Automatic steps"
            description="Limits and permissions for automatic workflow steps and routines."
          >
            <Select
              size="large"
              label="Automatic steps at once"
              value={String(settings.automaticStepLimit)}
              options={AUTOMATIC_LIMITS}
              disabled={busy}
              onChange={(value) => {
                change({ ...settings, automaticStepLimit: Number(value) });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Across all workflows and routines. Steps you start don’t wait.
            </p>
            <Switch
              checked={settings.allowAutomaticFullAccess}
              disabled={busy}
              label="Allow Full access in automatic steps"
              onChange={(allowAutomaticFullAccess) => {
                change({ ...settings, allowAutomaticFullAccess });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Lets automatic Antigravity steps without a per-step approval level run with Full
              access. Steps that explicitly choose Full access still use it.
            </p>
          </SettingsGroup>
          <SettingsGroup
            id="agent-mcp-heading"
            title="Agent MCP access"
            description="What ordinary agent sessions can read and change through MergeTray’s MCP server. Automatic and observation sessions never gain these tools."
          >
            <Switch
              checked={settings.allowCrossStreamReadsMcp}
              disabled={busy}
              label="Allow cross-stream reads"
              onChange={(allowCrossStreamReadsMcp) => {
                change({ ...settings, allowCrossStreamReadsMcp });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Read streams, context docs, reviews, Git/PR facts, sessions, workflow runs, and events
              outside the current stream tree, and refresh tracked pull requests.
            </p>
            <Switch
              checked={settings.allowCrossStreamOrchestrationMcp}
              disabled={busy}
              label="Allow cross-stream orchestration"
              onChange={(allowCrossStreamOrchestrationMcp) => {
                change({ ...settings, allowCrossStreamOrchestrationMcp });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Create top-level or cross-tree child streams, manage sessions, stream metadata, and
              reviews, and start, retry, or stop stream workflows outside the current stream tree.
            </p>
            <Switch
              checked={settings.allowWorkflowRunsMcp}
              disabled={busy}
              label="Allow running workflows"
              onChange={(allowWorkflowRunsMcp) => {
                change({ ...settings, allowWorkflowRunsMcp });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Start enabled routines and stream workflows, inspect run progress, and retry or cancel
              runs. Human review gates and Full-access workflows stay human-only.
            </p>
            <Switch
              checked={settings.allowWorkflowConfigurationMcp}
              disabled={busy}
              label="Allow workflow and trigger configuration"
              onChange={(allowWorkflowConfigurationMcp) => {
                change({ ...settings, allowWorkflowConfigurationMcp });
              }}
            />
            <p className="text-[var(--text-muted)]">
              Inspect, draft, edit, pause, and archive workflows and triggers. Enabling or editing
              active workflows still asks you first.
            </p>
          </SettingsGroup>
          <SessionBehaviorSettings settings={settings} disabled={busy} onChange={change} />
        </>
      )}
    </div>
  );
}

const AUTOMATIC_LIMITS = Array.from({ length: 20 }, (_, index) => {
  const limit = String(index + 1);
  return { value: limit, label: `${limit} at once` };
});

function WorkflowModelSettings({
  tools,
  settings,
  disabled,
  onChange,
}: {
  tools: ToolPaths;
  settings: Settings;
  disabled: boolean;
  onChange: (settings: Settings) => void;
}) {
  const choice = settings.workflowClassifier;
  const agents = AGENTS.filter(
    (agent) =>
      agent.id !== "antigravity" &&
      (agentPath(tools, agent.id) !== null || agent.id === choice?.provider),
  );
  return (
    <SettingsGroup
      id="workflow-model-heading"
      title="Workflow suggestions"
      description="The selected model reads short excerpts from completed turns in streams with a workflow."
    >
      <Select
        size="large"
        label="Workflow suggestion agent"
        value={choice?.provider ?? ""}
        disabled={disabled}
        options={[
          { value: "", label: "Off" },
          ...agents.map((agent) => ({ value: agent.id, label: agent.name })),
        ]}
        onChange={(value) => {
          const agent = agents.find(({ id }) => id === value);
          const model =
            agent?.id === "codex" ? "gpt-6-luna" : agent?.id === "claude_code" ? "haiku" : null;
          onChange({
            ...settings,
            workflowClassifier: agent ? { provider: agent.id, model, effort: null } : null,
          });
        }}
      />
      {choice !== null && (
        <ModelPicker
          size="large"
          fill
          provider={choice.provider}
          value={choice}
          allowDefault
          disabled={disabled}
          onChange={(model) => {
            onChange({ ...settings, workflowClassifier: { provider: choice.provider, ...model } });
          }}
        />
      )}
    </SettingsGroup>
  );
}

function AgentList({
  tools,
  settings,
  disabled,
  onCheck,
  onChange,
}: {
  tools: ToolPaths;
  settings: Settings;
  disabled: boolean;
  onCheck: () => void;
  onChange: (preference: AgentPreference) => void;
}) {
  const selected = settings.defaultAgent ?? "codex";
  return (
    <div className="flex flex-col gap-3" role="radiogroup" aria-label="Default agent">
      {AGENTS.map((agent) => {
        const installed = agentPath(tools, agent.id) !== null;
        return (
          <Box key={agent.id} variant="sunken" aria-label={agent.name}>
            <div className="agent-card-header">
              <span className="welcome-card-icon">
                <agent.icon />
              </span>
              <div className="min-w-0 flex-1">
                <h3>{agent.name}</h3>
                <p className="text-[var(--text-muted)]">{agent.subscription}</p>
              </div>
              <div className="agent-card-actions">
                {installed ? (
                  <span className="agent-card-status">Installed</span>
                ) : (
                  <span className="text-xs text-[var(--text-muted)]">Not installed</span>
                )}
                {(installed || selected === agent.id) && (
                  <button
                    type="button"
                    role="radio"
                    aria-checked={selected === agent.id}
                    className="agent-card-choice"
                    disabled={disabled || !installed}
                    onClick={() => {
                      onChange({ type: "default_agent", provider: agent.id });
                    }}
                  >
                    <span className="agent-radio" aria-hidden="true" />
                    {selected === agent.id ? "Default agent" : "Make default"}
                  </button>
                )}
                {!installed && (
                  <>
                    <Button
                      size="standard"
                      variant="outline"
                      onClick={() => void backend.openUrl(agent.setupUrl)}
                    >
                      Install guide
                    </Button>
                    <Button size="standard" variant="outline" onClick={onCheck}>
                      Check again
                    </Button>
                  </>
                )}
              </div>
            </div>
            {installed && (
              <>
                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border)] pt-3">
                  <span className="text-xs text-[var(--text-muted)]">
                    Default approval for new sessions and person-started steps
                  </span>
                  <ApprovalPicker
                    size="large"
                    provider={agent.id}
                    value={configuredApproval(settings, agent.id) ?? defaultApproval[agent.id]}
                    disabled={disabled}
                    onChange={(level) => {
                      onChange({
                        type: "approval_level",
                        provider: agent.id,
                        level: level ?? null,
                      });
                    }}
                  />
                </div>
                <Disclosure title="Models in menus" className="agent-card-disclosure">
                  <ModelVisibilitySettings
                    provider={agent.id}
                    settings={settings}
                    disabled={disabled}
                    onChange={(models) => {
                      onChange({ type: "model_selection", provider: agent.id, models });
                    }}
                  />
                </Disclosure>
              </>
            )}
          </Box>
        );
      })}
    </div>
  );
}
