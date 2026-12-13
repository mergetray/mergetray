import { Field, Label, Switch as HeadlessSwitch } from "@headlessui/react";

interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  disabled?: boolean;
}

const HEIGHT = 20;

/** A labeled switch for an on or off setting. */
export function Switch({ checked, onChange, label, disabled = false }: SwitchProps) {
  return (
    <Field disabled={disabled} className="flex items-start gap-2.5">
      <HeadlessSwitch
        checked={checked}
        onChange={onChange}
        className="group mt-0.5 inline-flex shrink-0 items-center rounded-full border border-solid border-[var(--border-strong)] bg-[var(--surface-hover)] p-0.5 data-checked:border-[var(--primary)] data-checked:bg-[var(--primary)] data-disabled:opacity-50 data-focus:outline-2 data-focus:outline-offset-2 data-focus:outline-[var(--focus)]"
        style={{ width: HEIGHT * 1.8, height: HEIGHT }}
      >
        <span
          className="block rounded-full bg-[var(--surface)] shadow-[var(--segmented-shadow)] transition-transform"
          style={{
            width: HEIGHT - 6,
            height: HEIGHT - 6,
            transform: checked ? `translateX(${String(HEIGHT * 0.8)}px)` : undefined,
          }}
        />
      </HeadlessSwitch>
      <Label className="block cursor-pointer leading-6 data-disabled:cursor-default data-disabled:opacity-50">
        {label}
      </Label>
    </Field>
  );
}
