import type { OracleConfig } from "../bindings/OracleConfig";
import type { OracleVoiceMode } from "../bindings/OracleVoiceMode";
import type { Settings } from "../bindings/Settings";
import { agentPath, configuredApproval } from "../lib/agentPreference";
import { defaultApproval } from "../lib/approvalPreference";
import { AGENTS } from "../lib/sessionProviders";
import { useSetupTools } from "../lib/useSetupTools";
import { ApprovalPicker } from "./ApprovalPicker";
import { Badge } from "./Badge";
import { Box } from "./Box";
import { Field } from "./Field";
import { MicrophoneIcon } from "./Icons";
import { ModelPicker } from "./ModelPicker";
import { Select } from "./Select";

const VOICE_MODES: { value: OracleVoiceMode; label: string }[] = [
  { value: "off", label: "Off (text only)" },
  { value: "push_to_talk", label: "Push to talk" },
  { value: "hands_free", label: "Hands-free conversation" },
];

export function defaultOracleConfig(settings: Settings): OracleConfig {
  const provider = settings.defaultAgent ?? "codex";
  return {
    provider,
    model: null,
    effort: null,
    approvalLevel: configuredApproval(settings, provider) ?? null,
    voice: {
      mode: "off",
      provider: null,
      model: null,
      voice: null,
    },
  };
}

/** Agent and upcoming voice configuration shown beneath the Oracle alpha toggle. */
export function OracleSettings({
  settings,
  disabled,
  onChange,
}: {
  settings: Settings;
  disabled: boolean;
  onChange: (next: Settings) => void;
}) {
  const { tools } = useSetupTools();
  const config = settings.oracle ?? defaultOracleConfig(settings);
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
    <Box variant="sunken" className="mt-2 flex flex-col gap-3">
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

      <div className="flex flex-col gap-2 border-t border-[var(--border)] pt-3">
        <div className="flex items-center gap-2">
          <MicrophoneIcon className="text-[var(--text-muted)]" />
          <span className="text-sm font-medium">Two-way voice</span>
          <Badge tone="neutral">Coming next</Badge>
        </div>
        <Field label="Voice mode">
          <Select
            size="large"
            fill
            label="Voice mode"
            value={config.voice?.mode ?? "off"}
            options={VOICE_MODES}
            disabled
            onChange={() => undefined}
          />
        </Field>
        <p className="text-xs text-[var(--text-muted)]">
          Voice model selection, push-to-talk, and spoken replies will plug directly into this
          Oracle session next.
        </p>
      </div>
    </Box>
  );
}
