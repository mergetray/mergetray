import { useModels, useSettings, useStreamDeviceContext } from "../api/queries";
import { effortLabel, findModel, modelLabel, modelOptions } from "../lib/modelOptions";
import type { DeviceId } from "../bindings/DeviceId";
import type { SessionProvider } from "../bindings/SessionProvider";
import { Select, type SelectOption } from "./Select";

/** A model and effort; `null` means the agent's default (from the user's own config). */
export interface ModelChoice {
  model: string | null;
  effort: string | null;
}

const DEFAULT = "";

interface ModelPickerProps {
  provider: SessionProvider;
  value: ModelChoice;
  onChange: (choice: ModelChoice) => void;
  /** Offer "Default" choices (for new sessions). Follow-ups start from the current values. */
  allowDefault: boolean;
  disabled?: boolean;
  /** The selects' size: large in forms and Settings, standard in compact toolbars. */
  size?: "standard" | "large";
  /** Share the container's width between the selects. */
  fill?: boolean;
  /** Explicit remote device override; defaults to surrounding stream context when present. */
  deviceId?: DeviceId;
}

/** Model and effort selects. Hidden when the agent can't list its models. */
export function ModelPicker({
  provider,
  value,
  onChange,
  allowDefault,
  disabled = false,
  size,
  fill = false,
  deviceId,
}: ModelPickerProps) {
  const contextDeviceId = useStreamDeviceContext();
  const targetDevice = deviceId ?? contextDeviceId;
  const models = useModels(provider, value.model, targetDevice);
  const settings = useSettings(targetDevice);
  if (!models.data || models.data.length === 0 || !settings.data) return null;
  const list = models.data;
  const selected = findModel(list, value.model) ?? list.find((model) => model.isDefault);
  const efforts = selected?.efforts ?? [];
  const unknownEffort = value.effort !== null && !efforts.includes(value.effort);

  const options = modelOptions(
    list,
    settings.data.hiddenModels,
    provider,
    value.model,
    allowDefault,
    settings.data.modelSelections,
  );
  const effortOptions: SelectOption[] = [
    ...(allowDefault || value.effort === null
      ? [
          {
            value: DEFAULT,
            label: selected?.defaultEffort
              ? `Default (${effortLabel(selected.defaultEffort)})`
              : "Default",
          },
        ]
      : []),
    ...(unknownEffort && value.effort !== null
      ? [{ value: value.effort, label: effortLabel(value.effort) }]
      : []),
    ...efforts.map((effort) => ({ value: effort, label: effortLabel(effort) })),
  ];

  return (
    <div className={fill ? "model-picker model-picker-fill" : "model-picker"}>
      <Select
        label="Model"
        preserveLabel
        {...(size === undefined ? {} : { size })}
        fill={fill}
        value={value.model ?? DEFAULT}
        valueLabel={modelLabel(list, value.model)}
        disabled={disabled || options.length === 0}
        options={options}
        onChange={(next) => {
          const model = next === DEFAULT ? null : next;
          const modelOption = findModel(list, model) ?? list.find((option) => option.isDefault);
          // Keep the effort if the new model supports it; otherwise fall back.
          const effort =
            value.effort !== null && modelOption?.efforts.includes(value.effort) === true
              ? value.effort
              : allowDefault
                ? null
                : (modelOption?.defaultEffort ?? null);
          onChange({ model, effort });
        }}
      />
      <Select
        label="Reasoning effort"
        preserveLabel
        selectionPrefix="Effort · "
        {...(size === undefined ? {} : { size })}
        fill={fill}
        value={value.effort ?? DEFAULT}
        disabled={disabled}
        options={effortOptions}
        onChange={(next) => {
          onChange({
            model: value.model,
            effort: next === DEFAULT ? null : next,
          });
        }}
      />
    </div>
  );
}
