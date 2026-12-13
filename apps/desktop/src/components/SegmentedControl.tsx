import { Radio, RadioGroup } from "@headlessui/react";
import { useLayoutEffect, useRef, type ReactNode } from "react";

import { useFieldState } from "./Field";

interface SegmentedOption<T extends string | number> {
  value: T;
  label: string;
  icon?: ReactNode;
  disabled?: boolean;
}

interface SegmentedControlProps<T extends string | number> {
  value: T;
  onChange: (value: T) => void;
  options: readonly SegmentedOption<T>[];
  /** Accessible name for the group. */
  label: string;
  /** micro 20px, compact 24px, standard 28px, large 32px. */
  size?: "micro" | "compact" | "standard" | "large";
  fill?: boolean;
  /** Show only each option's icon; its label names it and shows on hover. */
  iconOnly?: boolean;
  /** filled: a tinted track with a raised choice. outline: a bordered track
   *  with a neutral highlight that slides between choices. */
  variant?: "filled" | "outline";
  className?: string;
}

const tracks = {
  filled: "bg-[var(--segmented-track)] shadow-[inset_0_0_0_1px_var(--segmented-track-border)]",
  outline: "border border-[var(--border)] bg-transparent",
};

const checked = {
  filled:
    "data-checked:bg-[var(--segmented-thumb)] data-checked:font-medium data-checked:text-[var(--text)] data-checked:shadow-[var(--segmented-shadow)]",
  // The highlight is a separate piece that slides between choices.
  outline: "relative z-[1] data-checked:font-medium data-checked:text-[var(--text)]",
};

const heights = { micro: 20, compact: 24, standard: 28, large: 32 };

const sizes = {
  micro: "px-1.5 text-[11px]",
  compact: "px-2 text-[11.5px]",
  standard: "px-3 text-[13px]",
  large: "px-3.5 text-[13px]",
};

/** A single choice from a compact group, with arrow-key navigation. */
export function SegmentedControl<T extends string | number>({
  value,
  onChange,
  options,
  label,
  size,
  fill = false,
  iconOnly = false,
  variant = "filled",
  className,
}: SegmentedControlProps<T>) {
  const field = useFieldState();
  const resolvedSize = size ?? (field.inField ? "large" : "standard");
  const highlight = useRef<HTMLSpanElement>(null);
  const sliding = variant === "outline";
  // Put the highlight behind the chosen option, and keep it there as the
  // control resizes. It slides only once it has a place to slide from.
  useLayoutEffect(() => {
    const piece = highlight.current;
    const group = piece?.parentElement;
    if (!piece || !group) return;
    const place = () => {
      const choice = group.querySelector<HTMLElement>("[data-checked]");
      piece.hidden = choice === null;
      if (!choice) return;
      piece.style.width = `${String(choice.offsetWidth)}px`;
      piece.style.transform = `translateX(${String(choice.offsetLeft)}px)`;
    };
    place();
    const frame = requestAnimationFrame(() => {
      piece.setAttribute("data-ready", "");
    });
    const observer = new ResizeObserver(place);
    observer.observe(group);
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
    };
  }, [value, options]);
  return (
    <RadioGroup
      value={value}
      onChange={onChange}
      aria-label={label}
      className={`relative inline-flex shrink-0 items-stretch gap-0.5 rounded-[var(--radius)] ${tracks[variant]} p-[3px] ${fill ? "self-stretch" : "self-start"} ${className ?? ""}`}
      style={{ height: heights[resolvedSize], minHeight: heights[resolvedSize] }}
    >
      {sliding && <span ref={highlight} aria-hidden="true" className="segmented-highlight" />}
      {options.map((option) => (
        <Radio
          key={option.value}
          as="button"
          type="button"
          value={option.value}
          disabled={option.disabled ?? false}
          aria-label={iconOnly ? option.label : undefined}
          title={iconOnly ? option.label : undefined}
          className={`inline-flex min-w-0 items-center justify-center gap-1.5 rounded-[6px] border-0 bg-transparent text-[var(--text-muted)] transition-colors hover:text-[var(--text)] ${checked[variant]} data-disabled:opacity-50 ${fill ? "flex-1" : ""} ${sizes[resolvedSize]}`}
        >
          {option.icon}
          {!iconOnly && option.label}
        </Radio>
      ))}
    </RadioGroup>
  );
}
