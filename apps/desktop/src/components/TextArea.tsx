import { Textarea } from "@headlessui/react";
import { useLayoutEffect, useRef, type RefObject, type TextareaHTMLAttributes } from "react";

import { expandTypedShortcode } from "../lib/emoji";
import { submitOnEnter } from "../lib/submitShortcut";
import { useFieldState } from "./Field";

export interface TextAreaProps extends Pick<
  TextareaHTMLAttributes<HTMLTextAreaElement>,
  | "onKeyDown"
  | "onPaste"
  | "onSelect"
  | "onInput"
  | "onBlur"
  | "onFocus"
  | "autoComplete"
  | "spellCheck"
  | "readOnly"
  | "role"
  | "aria-describedby"
  | "aria-controls"
  | "aria-activedescendant"
  | "aria-expanded"
  | "aria-autocomplete"
> {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder?: string;
  rows?: number;
  autoGrow?: boolean;
  maxRows?: number;
  mono?: boolean;
  invalid?: boolean;
  disabled?: boolean;
  /** Submit the surrounding form on plain Enter; Shift+Enter inserts a line. */
  onSubmit?: boolean;
  variant?: "outline" | "ghost";
  autoFocus?: boolean;
  className?: string;
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  /** Re-measures an auto-growing field when it changes, for layout the value doesn't show (an indent). */
  remeasureKey?: string | number;
}

/** A labeled multiline field with shared appearance and form submission behavior. */
export function TextArea({
  value,
  onChange,
  label,
  placeholder,
  rows = 3,
  autoGrow = false,
  maxRows,
  mono = false,
  invalid = false,
  disabled = false,
  onSubmit = false,
  variant = "outline",
  autoFocus = false,
  className,
  inputRef,
  remeasureKey,
  onKeyDown,
  onInput,
  ...inputProps
}: TextAreaProps) {
  const field = useFieldState();
  const localRef = useRef<HTMLTextAreaElement>(null);
  const ref = inputRef ?? localRef;

  useLayoutEffect(() => {
    const field = ref.current;
    if (!autoGrow || field === null) return;
    const grow = () => {
      // Measuring at its natural height shrinks the field for a moment. Its box keeps its height
      // meanwhile, so nothing around it moves: a chat at the bottom above a composer would lose
      // its scroll position each keystroke and jump back.
      const box = field.parentElement;
      const heldMinHeight = box?.style.minHeight ?? "";
      if (box) box.style.minHeight = `${String(box.offsetHeight)}px`;
      field.style.height = "auto";
      const style = getComputedStyle(field);
      const lineHeight = Number.parseFloat(style.lineHeight);
      // The height includes the border (border-box); `scrollHeight` doesn't.
      const borders =
        (Number.parseFloat(style.borderTopWidth) || 0) +
        (Number.parseFloat(style.borderBottomWidth) || 0);
      field.style.height = `${String(Math.min(field.scrollHeight + borders, maxRows ? lineHeight * maxRows + 16 : Infinity))}px`;
      if (box) box.style.minHeight = heldMinHeight;
    };
    grow();
    // Lines rewrap when the field gets narrower or wider.
    const view = field.ownerDocument.defaultView;
    if (typeof view?.ResizeObserver === "undefined") return;
    let width = field.clientWidth;
    const observer = new view.ResizeObserver(() => {
      if (field.clientWidth === width) return;
      width = field.clientWidth;
      grow();
    });
    observer.observe(field);
    return () => {
      observer.disconnect();
    };
  }, [autoGrow, maxRows, value, remeasureKey, ref]);

  return (
    <Textarea
      {...inputProps}
      ref={ref}
      value={value}
      onInput={(event) => {
        if (!mono) expandTypedShortcode(event.currentTarget, event.nativeEvent);
        onInput?.(event);
      }}
      onChange={(event) => {
        onChange(event.target.value);
      }}
      onKeyDown={(event) => {
        onKeyDown?.(event);
        if (onSubmit && !event.defaultPrevented) submitOnEnter(event);
      }}
      aria-label={label}
      invalid={invalid || field.invalid}
      required={field.required}
      placeholder={placeholder}
      rows={rows}
      disabled={disabled}
      autoFocus={autoFocus}
      className={[
        "w-full min-w-0 rounded-[var(--radius)] px-2.5 py-[7px] text-[var(--text)] leading-normal placeholder:text-[var(--text-faint)] focus-visible:outline-2 disabled:cursor-not-allowed disabled:opacity-50",
        variant === "outline" ? "bg-[var(--surface)]" : "bg-transparent",
        invalid || field.invalid
          ? "border border-solid border-[var(--danger)] focus-visible:outline-[var(--danger)]"
          : variant === "outline"
            ? "border border-solid border-[var(--border-strong)] focus-visible:outline-[var(--focus)]"
            : "border border-transparent focus-visible:outline-[var(--focus)]",
        mono ? "font-[family-name:var(--font-mono)]" : "",
        "resize-none overflow-y-auto",
        className ?? "",
      ]
        .filter(Boolean)
        .join(" ")}
      style={{ userSelect: "text" }}
    />
  );
}
