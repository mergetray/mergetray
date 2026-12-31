import { Button as HeadlessButton } from "@headlessui/react";
import { forwardRef, type ReactNode } from "react";

import { Spinner } from "./Spinner";

export type ButtonVariant = "solid" | "outline" | "ghost" | "link";
export type ButtonSize = "micro" | "compact" | "standard" | "large";

export interface ButtonProps {
  variant?: ButtonVariant;
  /** micro 20px, compact 24px, standard 28px, large 32px. */
  size?: ButtonSize;
  type?: "button" | "submit" | "reset";
  form?: string;
  disabled?: boolean;
  loading?: boolean;
  className?: string;
  title?: string;
  iconLeft?: ReactNode;
  iconRight?: ReactNode;
  children: ReactNode;
  onClick?: () => void;
}

const variants: Record<ButtonVariant, string> = {
  solid:
    "border border-solid border-[var(--primary)] bg-[var(--primary)] text-[var(--primary-text)] hover:bg-[var(--primary)] hover:opacity-[0.88]",
  outline:
    "border border-solid border-[var(--border-strong)] bg-[var(--surface)] text-[var(--text)] hover:bg-[var(--surface-hover)]",
  ghost:
    "border-0 bg-transparent text-inherit hover:bg-[var(--surface-hover)] hover:text-[var(--text)]",
  link: "cursor-pointer disabled:cursor-default border-0 bg-transparent text-inherit hover:text-[var(--text)] hover:underline underline-offset-2",
};

/** micro 20px, compact 24px, standard 28px, large 32px. */
const heights: Record<ButtonSize, number> = {
  micro: 20,
  compact: 24,
  standard: 28,
  large: 32,
};

const sizes: Record<ButtonSize, string> = {
  micro: "gap-1 px-1.5 text-[11px] [&_svg]:size-[13px]",
  compact: "gap-1.5 px-2 text-[11px] [&_svg]:size-[13px]",
  standard: "gap-1.5 px-2.5 text-[13px] [&_svg]:size-[14px]",
  large: "gap-1.5 px-3 text-[13px] [&_svg]:size-4",
};

const base =
  "inline-flex appearance-none items-center justify-center rounded-[var(--radius)] font-medium disabled:opacity-50";

/** Shared text button with solid, outline, ghost, and inline link styles. */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = "outline",
    size = "standard",
    type = "button",
    disabled = false,
    loading = false,
    className,
    title,
    iconLeft,
    iconRight,
    children,
    onClick,
    ...buttonProps
  },
  ref,
) {
  return (
    <HeadlessButton
      ref={ref}
      type={type}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      title={title}
      data-variant={variant}
      style={{
        boxSizing: "border-box",
        height: variant === "link" ? "auto" : heights[size],
        minHeight: variant === "link" ? 0 : heights[size],
        maxHeight: variant === "link" ? "none" : heights[size],
        lineHeight: variant === "link" ? 1.35 : 1,
        paddingTop: 0,
        paddingBottom: 0,
      }}
      onClick={onClick}
      className={[
        base,
        variants[variant],
        variant === "link"
          ? "min-w-0 max-w-full gap-1 p-0 text-left whitespace-normal [&_svg]:size-3"
          : `shrink-0 whitespace-nowrap ${sizes[size]}`,
        className ?? "",
      ]
        .filter((part) => part !== "")
        .join(" ")}
      {...buttonProps}
    >
      {loading ? (
        <span className="inline-flex [&_svg]:size-[1em]" aria-hidden="true">
          <Spinner label="Working" />
        </span>
      ) : (
        iconLeft
      )}
      {children}
      {iconRight}
    </HeadlessButton>
  );
});
