import { Input } from "@headlessui/react";
import type { ComponentPropsWithRef, ReactNode } from "react";

import { expandTypedShortcode } from "../lib/emoji";
import { useFieldState } from "./Field";

type TextInputSize = "micro" | "compact" | "standard" | "large";
type TextInputVariant = "outline" | "ghost";

interface TextInputProps extends Pick<
  ComponentPropsWithRef<"input">,
  | "ref"
  | "onKeyDown"
  | "onFocus"
  | "onBlur"
  | "autoComplete"
  | "role"
  | "aria-controls"
  | "aria-activedescendant"
  | "aria-expanded"
  | "aria-autocomplete"
> {
  value: string;
  onChange: (value: string) => void;
  /** Accessible name, including when a visible label surrounds the input. */
  label: string;
  placeholder?: string;
  size?: TextInputSize;
  variant?: TextInputVariant;
  type?: "text" | "number" | "password" | "url" | "search" | "date" | "time" | "datetime-local";
  invalid?: boolean;
  disabled?: boolean;
  /** Focusable and selectable, but not editable; unlike `disabled`, not dimmed. */
  readOnly?: boolean;
  /** The native `size`, for inputs whose width comes from their surroundings. */
  htmlSize?: number;
  mono?: boolean;
  noAutoCorrect?: boolean;
  iconLeft?: ReactNode;
  fill?: boolean;
  autoFocus?: boolean;
  onSubmit?: () => void;
  onEscape?: () => void;
  /** A number, or a `YYYY-MM-DD` string for date inputs. */
  min?: number | string;
  /** A number, or a `YYYY-MM-DD` string for date inputs. */
  max?: number | string;
  step?: number;
  list?: string;
  className?: string;
}

const heights: Record<TextInputSize, number> = {
  micro: 20,
  compact: 24,
  standard: 28,
  large: 32,
};

const sizes: Record<TextInputSize, string> = {
  micro: "gap-1 px-1.5 text-[11px]",
  compact: "gap-1.5 px-2 text-[11px]",
  standard: "gap-1.5 px-2.5 text-[13px]",
  large: "gap-1.5 px-3 text-[13px]",
};

/** A labeled single-line input with shared sizes, variants, and states. */
export function TextInput({
  value,
  onChange,
  label,
  placeholder,
  size = "large",
  variant = "outline",
  type = "text",
  invalid = false,
  disabled = false,
  readOnly = false,
  htmlSize,
  mono = false,
  noAutoCorrect = false,
  iconLeft,
  fill = true,
  autoFocus,
  onSubmit,
  onEscape,
  min,
  max,
  step,
  list,
  className,
  ref,
  onKeyDown,
  onFocus,
  onBlur,
  autoComplete,
  ...accessibility
}: TextInputProps) {
  const field = useFieldState();
  const isInvalid = invalid || field.invalid;
  return (
    <span
      className={[
        "inline-flex min-w-0 items-center rounded-[var(--radius)] text-[var(--text)] focus-within:ring-2 focus-within:ring-offset-1 focus-within:ring-offset-[var(--surface)] has-disabled:opacity-50",
        variant === "outline" ? "bg-[var(--surface)]" : "bg-transparent",
        isInvalid
          ? "border border-solid border-[var(--danger)] focus-within:ring-[var(--danger)]"
          : variant === "outline"
            ? "border border-solid border-[var(--border-strong)] focus-within:ring-[var(--focus)]"
            : "border border-transparent focus-within:ring-[var(--focus)]",
        sizes[size],
        className ?? "",
      ]
        .filter(Boolean)
        .join(" ")}
      style={{
        height: heights[size],
        minHeight: heights[size],
        width: fill ? "100%" : undefined,
      }}
    >
      {iconLeft && <span className="shrink-0 text-[var(--text-muted)]">{iconLeft}</span>}
      <Input
        {...accessibility}
        ref={ref ?? null}
        type={type}
        value={value}
        onInput={(event) => {
          if (!mono && !noAutoCorrect && (type === "text" || type === "search"))
            expandTypedShortcode(event.currentTarget, event.nativeEvent);
        }}
        onChange={(event) => {
          onChange(event.target.value);
        }}
        onFocus={onFocus}
        onBlur={onBlur}
        onKeyDown={(event) => {
          onKeyDown?.(event);
          if (event.defaultPrevented || event.nativeEvent.isComposing) return;
          if (event.key === "Enter" && onSubmit) {
            event.preventDefault();
            onSubmit();
          }
          if (event.key === "Escape") onEscape?.();
        }}
        aria-label={label}
        invalid={invalid || field.invalid}
        required={field.required}
        placeholder={placeholder}
        disabled={disabled}
        readOnly={readOnly}
        size={htmlSize}
        autoFocus={autoFocus ?? false}
        autoComplete={noAutoCorrect ? "off" : autoComplete}
        autoCorrect={noAutoCorrect ? "off" : undefined}
        autoCapitalize={noAutoCorrect ? "none" : undefined}
        spellCheck={noAutoCorrect ? false : undefined}
        min={min}
        max={max}
        step={step}
        list={list}
        className={[
          "min-w-0 flex-1 border-0 bg-transparent p-0 text-inherit outline-none placeholder:text-[var(--text-faint)] focus-visible:outline-none disabled:cursor-not-allowed",
          mono ? "font-[family-name:var(--font-mono)]" : "",
        ]
          .filter(Boolean)
          .join(" ")}
      />
    </span>
  );
}
