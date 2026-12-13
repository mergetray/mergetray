import { Listbox, ListboxButton, ListboxOption, ListboxOptions } from "@headlessui/react";
import { useRef, type ReactNode, type RefObject } from "react";

import { ChevronIcon } from "./Icons";
import { useFieldState } from "./Field";
import { useTopLayerPopover } from "./useTopLayerPopover";

/** standard 28px, large 32px. */
type SelectSize = "standard" | "large";

export interface SelectOption {
  value: string;
  label: string;
}

interface SelectProps {
  /** standard 28px, large 32px. */
  size?: SelectSize;
  value: string;
  options: readonly SelectOption[];
  onChange: (value: string) => void;
  /** Accessible name. The visible label, when there is one, sits beside this control. */
  label: string;
  /** Keep `aria-label` even inside `<Field>`, for multi-select composites like ModelPicker. */
  preserveLabel?: boolean;
  selectionPrefix?: string;
  /** What to show for a value none of the options has (such as a hidden choice). */
  valueLabel?: string | undefined;
  disabled?: boolean;
  /** Stretch to the width of the parent. */
  fill?: boolean;
}

const heights: Record<SelectSize, number> = {
  standard: 28,
  large: 32,
};

const sizes: Record<SelectSize, string> = {
  standard: "gap-1.5 px-2.5 text-[13px] [&_svg]:size-[14px]",
  large: "gap-1.5 px-3 text-[13px] [&_svg]:size-4",
};

const trigger =
  "inline-flex max-w-full min-w-0 shrink-0 appearance-none items-center justify-between rounded-[var(--radius)] border border-solid border-[var(--border-strong)] bg-[var(--surface)] text-left font-medium whitespace-nowrap text-[var(--text)] hover:bg-[var(--surface-hover)] disabled:opacity-50";

/**
 * A single choice from a menu. Built on the Headless UI listbox so the menu is
 * ours, not the operating system's native select.
 */
export function Select({
  size,
  value,
  options,
  onChange,
  label,
  preserveLabel = false,
  selectionPrefix,
  valueLabel,
  disabled = false,
  fill = false,
}: SelectProps) {
  const field = useFieldState();
  const resolvedSize = size ?? (field.inField ? "large" : "standard");
  const buttonRef = useRef<HTMLButtonElement>(null);
  const selected = options.find((option) => option.value === value);

  return (
    <Listbox value={value} onChange={onChange} disabled={disabled}>
      {({ open }) => (
        <>
          <ListboxButton
            ref={buttonRef}
            type="button"
            aria-label={field.inField && !preserveLabel ? undefined : label}
            aria-invalid={field.invalid || undefined}
            aria-required={field.required || undefined}
            className={`${trigger} ${sizes[resolvedSize]}`}
            style={{
              boxSizing: "border-box",
              width: fill ? "100%" : undefined,
              height: heights[resolvedSize],
              minHeight: heights[resolvedSize],
              maxHeight: heights[resolvedSize],
              // Keep enough vertical room for descenders inside the truncated label span.
              lineHeight: 1.4,
              paddingTop: 0,
              paddingBottom: 0,
            }}
          >
            <span className="min-w-0 flex-1 truncate">
              {selectionPrefix}
              {selected?.label ?? valueLabel ?? value}
            </span>
            <ChevronIcon className="shrink-0 rotate-90 text-[var(--text-muted)]" />
          </ListboxButton>
          <SelectMenu buttonRef={buttonRef} open={open}>
            {options.map((option) => (
              <ListboxOption
                key={option.value}
                value={option.value}
                className="cursor-default rounded-[5px] px-2.5 py-1.5 text-left text-[13px] text-[var(--text)] data-focus:bg-[var(--surface-hover)] data-selected:font-medium data-disabled:opacity-50"
              >
                {option.label}
              </ListboxOption>
            ))}
          </SelectMenu>
        </>
      )}
    </Listbox>
  );
}

/** The open menu, drawn in the top layer so a dialog or a scroller cannot clip it. */
function SelectMenu({
  buttonRef,
  open,
  children,
}: {
  buttonRef: RefObject<HTMLButtonElement | null>;
  open: boolean;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLElement>(null);
  useTopLayerPopover(buttonRef, panelRef, open);

  return (
    <ListboxOptions
      ref={panelRef}
      popover="manual"
      className="flex flex-col gap-0.5 overflow-y-auto rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] p-1 shadow-[var(--shadow)] outline-none"
      style={{
        position: "fixed",
        margin: 0,
        width: "max-content",
        maxWidth: "min(360px, calc(100vw - 16px))",
        maxHeight: 280,
      }}
    >
      {children}
    </ListboxOptions>
  );
}
