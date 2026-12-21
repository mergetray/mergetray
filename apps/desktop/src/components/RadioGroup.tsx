import { Radio, RadioGroup as HeadlessRadioGroup } from "@headlessui/react";

interface RadioOption<T extends string> {
  value: T;
  label: string;
  description?: string;
  disabled?: boolean;
}

interface RadioGroupProps<T extends string> {
  value: T;
  onChange: (value: T) => void;
  options: readonly RadioOption<T>[];
  label: string;
  disabled?: boolean;
  size?: "micro" | "compact" | "standard" | "large";
  /** Cards: each choice is a large bordered tile, for a choice that frames what follows. */
  variant?: "plain" | "cards";
  className?: string;
}

const sizes = { micro: 20, compact: 24, standard: 28, large: 32 };

/** A labeled set of exclusive choices with arrow-key navigation. */
export function RadioGroup<T extends string>({
  value,
  onChange,
  options,
  label,
  disabled = false,
  size = "micro",
  variant = "plain",
  className,
}: RadioGroupProps<T>) {
  const cards = variant === "cards";
  return (
    <HeadlessRadioGroup
      value={value}
      onChange={onChange}
      disabled={disabled}
      aria-label={label}
      className={
        cards
          ? `grid grid-cols-2 gap-2 ${className ?? ""}`
          : `flex flex-wrap gap-x-5 gap-y-2 ${className ?? ""}`
      }
    >
      {options.map((option) => (
        <Radio
          key={option.value}
          value={option.value}
          disabled={option.disabled ?? false}
          className={
            cards
              ? "group flex cursor-pointer items-start gap-2.5 rounded-[10px] border border-solid border-[var(--border)] bg-[var(--surface)] px-3.5 py-3 text-left outline-none data-checked:border-[var(--primary)] data-checked:shadow-[0_0_0_1px_var(--primary)] data-disabled:cursor-default data-disabled:opacity-50 data-focus:outline-2 data-focus:outline-offset-2 data-focus:outline-[var(--focus)] data-hover:not-data-checked:not-data-disabled:border-[var(--border-strong)]"
              : "group flex cursor-pointer items-start gap-2.5 outline-none data-disabled:cursor-default data-disabled:opacity-50"
          }
        >
          <span
            className="mt-0.5 inline-flex shrink-0 items-center justify-center rounded-full border border-solid border-[var(--border-strong)] bg-[var(--surface)] group-data-checked:border-[var(--primary)] group-data-focus:outline-2 group-data-focus:outline-offset-2 group-data-focus:outline-[var(--focus)]"
            style={{ width: sizes[size], height: sizes[size] }}
          >
            <span className="size-2.5 rounded-full bg-[var(--primary)] opacity-0 group-data-checked:opacity-100" />
          </span>
          <span>
            <span className={cards ? "block leading-6 font-medium" : "block leading-6"}>
              {option.label}
            </span>
            {option.description && (
              <span className="block text-[var(--text-muted)]">{option.description}</span>
            )}
          </span>
        </Radio>
      ))}
    </HeadlessRadioGroup>
  );
}
