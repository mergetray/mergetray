import { useSettings, useStreamDeviceContext } from "../api/queries";
import type { ApprovalLevel } from "../bindings/ApprovalLevel";
import type { DeviceId } from "../bindings/DeviceId";
import type { SessionProvider } from "../bindings/SessionProvider";
import { configuredApproval } from "../lib/agentPreference";
import { approvalOptions, defaultApproval } from "../lib/approvalPreference";
import { Select } from "./Select";
import { ModelPicker } from "./ModelPicker";
import type { SessionChoice } from "./useSessionDraft";

export function ApprovalPicker({
  provider,
  value,
  onChange,
  disabled = false,
  allowDefault = false,
  size,
  fill = false,
  preserveLabel = false,
  selectionPrefix = "Approval · ",
  deviceId,
}: {
  provider: SessionProvider;
  value: ApprovalLevel | undefined;
  onChange: (value: ApprovalLevel | undefined) => void;
  disabled?: boolean;
  allowDefault?: boolean;
  size?: "standard" | "large";
  fill?: boolean;
  preserveLabel?: boolean;
  selectionPrefix?: string;
  deviceId?: DeviceId;
}) {
  const contextDeviceId = useStreamDeviceContext();
  const settings = useSettings(deviceId ?? contextDeviceId).data;
  const choices = approvalOptions[provider];
  const fallback = allowDefault
    ? ""
    : (configuredApproval(settings, provider) ?? defaultApproval[provider]);
  return (
    <Select
      label="Approval"
      preserveLabel={preserveLabel}
      selectionPrefix={selectionPrefix}
      {...(size === undefined ? {} : { size })}
      fill={fill}
      value={value ?? fallback}
      options={allowDefault ? [{ value: "", label: "Agent default" }, ...choices] : choices}
      disabled={disabled}
      onChange={(next) => {
        onChange(choices.find(({ value }) => value === next)?.value);
      }}
    />
  );
}

export function SessionOptions({
  provider,
  choice,
  onChange,
  allowDefault,
  disabled,
  size,
  observation = false,
  deviceId,
}: {
  provider: SessionProvider;
  choice: SessionChoice;
  onChange: (choice: SessionChoice) => void;
  allowDefault: boolean;
  disabled: boolean;
  size?: "standard" | "large";
  observation?: boolean;
  deviceId?: DeviceId;
}) {
  return (
    <>
      <ModelPicker
        provider={provider}
        value={choice}
        allowDefault={allowDefault}
        disabled={disabled}
        {...(size === undefined ? {} : { size })}
        {...(deviceId === undefined ? {} : { deviceId })}
        onChange={(model) => {
          onChange({ ...choice, ...model });
        }}
      />
      {!observation && (
        <div className="model-picker">
          <ApprovalPicker
            provider={provider}
            value={choice.approvalLevel}
            disabled={disabled}
            preserveLabel
            {...(size === undefined ? {} : { size })}
            {...(deviceId === undefined ? {} : { deviceId })}
            onChange={(approvalLevel) => {
              onChange({ ...choice, approvalLevel });
            }}
          />
        </div>
      )}
    </>
  );
}
