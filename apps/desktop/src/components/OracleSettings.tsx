import type { AgentTools } from "../bindings/AgentTools";
import type { OracleConfig } from "../bindings/OracleConfig";
import type { OracleVoiceConfig } from "../bindings/OracleVoiceConfig";
import type { Settings } from "../bindings/Settings";
import { agentPath, configuredApproval, initialDefaultAgent } from "../lib/agentPreference";
import { defaultApproval } from "../lib/approvalPreference";
import { AGENTS } from "../lib/sessionProviders";
import { useSetupTools } from "../lib/useSetupTools";
import { DEFAULT_VOICE_VOLUME } from "../lib/voice/player";
import { ApprovalPicker } from "./ApprovalPicker";
import { Box } from "./Box";
import { Field } from "./Field";
import { ModelPicker } from "./ModelPicker";
import { OracleVoiceSettings } from "./OracleVoiceSettings";
import { Select } from "./Select";

const defaultVoice: OracleVoiceConfig = {
  mode: "off",
  provider: null,
  model: null,
  voice: null,
  speedPercent: 100,
  volumePercent: DEFAULT_VOICE_VOLUME,
  pause: "balanced",
};

/** Dingus's agent until someone picks one: the default agent, or else an installed one. */
export function defaultOracleConfig(
  settings: Settings,
  tools: AgentTools | undefined,
): OracleConfig {
  const provider = settings.defaultAgent ?? (tools && initialDefaultAgent(tools)) ?? "codex";
  return {
    provider,
    model: null,
    effort: null,
    approvalLevel: configuredApproval(settings, provider) ?? null,
    voice: defaultVoice,
  };
}

/** Whether Dingus's agent depends on what is installed, and that isn't known yet. */
export function awaitingOracleAgent(
  settings: Settings,
  { tools, error }: { tools: AgentTools | undefined; error: unknown },
): boolean {
  return (
    settings.oracle === null &&
    settings.defaultAgent === null &&
    tools === undefined &&
    error === null
  );
}

/** Agent and voice configuration for Dingus the Oracle. */
export function OracleSettings({
  settings,
  disabled: busy,
  onChange,
}: {
  settings: Settings;
  disabled: boolean;
  onChange: (next: Settings) => void;
}) {
  const setup = useSetupTools();
  const { tools } = setup;
  const config = settings.oracle ?? defaultOracleConfig(settings, tools);
  // A change saves the whole config, so don't save a guessed agent with it.
  const disabled = busy || awaitingOracleAgent(settings, setup);
  const agents =
    tools === undefined
      ? AGENTS
      : AGENTS.filter(
          (agent) => agentPath(tools, agent.id) !== null || agent.id === config.provider,
        );

  const updateOracle = (patch: Partial<OracleConfig>) => {
    onChange({
      ...settings,
      oracle: { ...config, ...patch },
    });
  };

  return (
    <Box variant="sunken" className="flex flex-col gap-3">
      <div className="flex flex-col gap-2">
        <Field label="Oracle agent">
          <Select
            size="large"
            fill
            label="Oracle agent"
            value={config.provider}
            disabled={disabled}
            options={agents.map((agent) => ({ value: agent.id, label: agent.name }))}
            onChange={(value) => {
              const agent = agents.find(({ id }) => id === value);
              if (agent === undefined) return;
              updateOracle({
                provider: agent.id,
                model: null,
                effort: null,
                approvalLevel: configuredApproval(settings, agent.id) ?? null,
              });
            }}
          />
        </Field>
        <div className="flex flex-wrap items-center gap-3">
          <Field label="Model" className="min-w-[200px] flex-1">
            <ModelPicker
              size="large"
              fill
              provider={config.provider}
              value={{ model: config.model, effort: config.effort }}
              allowDefault
              disabled={disabled}
              onChange={(choice) => {
                updateOracle({ model: choice.model, effort: choice.effort });
              }}
            />
          </Field>
          <Field label="Approval level">
            <ApprovalPicker
              size="large"
              provider={config.provider}
              value={config.approvalLevel ?? defaultApproval[config.provider]}
              disabled={disabled}
              onChange={(level) => {
                updateOracle({ approvalLevel: level ?? null });
              }}
            />
          </Field>
        </div>
        <p className="text-xs text-[var(--text-muted)]">
          The Oracle session automatically receives workspace-wide MCP access without loosening
          permissions for regular coding agents.
        </p>
      </div>

      <OracleVoiceSettings
        disabled={disabled}
        config={config.voice ?? defaultVoice}
        onChange={(voice) => {
          updateOracle({ voice });
        }}
      />
    </Box>
  );
}
