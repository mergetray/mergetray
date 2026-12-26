import { Checkbox as HeadlessCheckbox, Description, Field, Label } from "@headlessui/react";
import type { CSSProperties } from "react";

type CheckboxStyle = CSSProperties & { "--checkbox-color"?: string; "--checkbox-check"?: string };

interface CheckboxProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  description?: string;
  disabled?: boolean;
  hideLabel?: boolean;
  /** Smaller, for a checklist in text. Read-only ones keep full strength. */
  compact?: boolean;
  /** Some but not all of a group: shows a minus instead of a check. */
  indeterminate?: boolean;
  /** Fills and outlines the box in this color, such as a chart series'. */
  color?: string;
  /** The check's color on a `color` fill; white unless the fill is light. */
  checkColor?: string;
}

/** A labeled checkbox for independent choices. */
export function Checkbox({
  checked,
  onChange,
  label,
  description,
  disabled = false,
  hideLabel = false,
  compact = false,
  indeterminate = false,
  color,
  checkColor,
}: CheckboxProps) {
  const size = compact ? 15 : 20;
  const style: CheckboxStyle = { width: size, height: size };
  if (color !== undefined) style["--checkbox-color"] = color;
  if (checkColor !== undefined) style["--checkbox-check"] = checkColor;
  const tone =
    color === undefined
      ? `${compact ? "border-[var(--text-muted)] bg-transparent" : "border-[var(--border-strong)] bg-[var(--surface)]"} text-[var(--primary-text)] data-checked:border-[var(--primary)] data-checked:bg-[var(--primary)] data-indeterminate:border-[var(--primary)] data-indeterminate:bg-[var(--primary)]`
      : "border-[var(--checkbox-color)] bg-transparent text-[var(--checkbox-check,white)] data-checked:bg-[var(--checkbox-color)] data-indeterminate:bg-[var(--checkbox-color)]";
  return (
    <Field as="span" disabled={disabled} className="flex items-start gap-2.5">
      <HeadlessCheckbox
        as="button"
        type="button"
        disabled={disabled}
        aria-label={hideLabel ? label : undefined}
        checked={checked}
        indeterminate={indeterminate}
        onChange={onChange}
        className={`group ${compact ? "" : "mt-0.5"} inline-flex cursor-pointer data-disabled:cursor-default shrink-0 items-center justify-center rounded-[4px] border border-solid ${tone} ${compact ? "" : "data-disabled:opacity-50"} data-focus:outline-2 data-focus:outline-offset-2 data-focus:outline-[var(--focus)]`}
        style={style}
      >
        {indeterminate ? (
          <svg
            className={`block ${compact ? "size-3" : "size-3.5"}`}
            viewBox="0 0 16 16"
            fill="none"
            aria-hidden="true"
          >
            <path d="M4 8h8" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
          </svg>
        ) : (
          <svg
            className={`hidden ${compact ? "size-3" : "size-3.5"} group-data-checked:block`}
            viewBox="0 0 16 16"
            fill="none"
            aria-hidden="true"
          >
            <path
              d="m3 8 3.2 3.2L13 4.5"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        )}
      </HeadlessCheckbox>
      {!hideLabel && (
        <span className="min-w-0">
          <Label className="block cursor-pointer leading-6 data-disabled:cursor-default data-disabled:opacity-50">
            {label}
          </Label>
          {description && (
            <Description className="block text-[var(--text-muted)]">{description}</Description>
          )}
        </span>
      )}
    </Field>
  );
}
