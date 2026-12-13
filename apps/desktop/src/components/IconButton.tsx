import { Button as HeadlessButton } from "@headlessui/react";
import type { ReactNode } from "react";

import { Spinner } from "./Spinner";
import type { ButtonVariant } from "./Button";

type IconButtonVariant = Exclude<ButtonVariant, "link">;
type IconButtonSize = "micro" | "compact" | "standard" | "large";

interface IconButtonProps {
  variant?: IconButtonVariant;
  /** micro 16px, compact 24px, standard 28px, large 32px. */
  size?: IconButtonSize;
  disabled?: boolean;
  loading?: boolean;
  className?: string;
  /** Accessible name. An icon button has no visible text. */
  label: string;
  title?: string;
  /** Toggle that's currently on, such as the sidebar being open. */
  pressed?: boolean;
  children: ReactNode;
  /** `submit` makes it its form's submit button. */
  type?: "button" | "submit";
  onClick?: () => void;
}

const variants: Record<IconButtonVariant, string> = {
  solid:
    "border border-solid border-[var(--primary)] bg-[var(--primary)] text-[var(--primary-text)] hover:bg-[var(--primary)] hover:opacity-[0.88] data-pressed:opacity-100",
  outline:
    "border border-solid border-[var(--border-strong)] bg-[var(--surface)] text-[var(--text)] hover:bg-[var(--surface-hover)] data-pressed:bg-[var(--surface-selected)]",
  ghost:
    "border-0 bg-transparent text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text)] data-pressed:bg-[var(--surface-selected)] data-pressed:text-[var(--text)]",
};

/** Square. Micro is tighter than a text button: 16px. The rest match Button. */
const heights: Record<IconButtonSize, number> = {
  micro: 16,
  compact: 24,
  standard: 28,
  large: 32,
};

const icons: Record<IconButtonSize, string> = {
  micro: "[&_svg]:size-3",
  compact: "[&_svg]:size-[13px]",
  standard: "[&_svg]:size-[14px]",
  large: "[&_svg]:size-4",
};

const base =
  "inline-flex shrink-0 appearance-none items-center justify-center rounded-[var(--radius)] disabled:opacity-50";

/** An icon with no label. Same variants as Button, plus a pressed toggle state. */
export function IconButton({
  variant = "ghost",
  size = "micro",
  disabled = false,
  loading = false,
  className,
  label,
  title,
  pressed,
  children,
  type = "button",
  onClick,
}: IconButtonProps) {
  const side = heights[size];
  return (
    <HeadlessButton
      type={type}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
      aria-label={label}
      title={title ?? label}
      aria-pressed={pressed}
      data-variant={variant}
      data-pressed={pressed ? "" : undefined}
      style={{
        boxSizing: "border-box",
        width: side,
        height: side,
        minWidth: side,
        minHeight: side,
        padding: 0,
        lineHeight: 1,
        borderRadius: size === "micro" ? 4 : undefined,
      }}
      onClick={onClick}
      className={[base, variants[variant], icons[size], className ?? ""]
        .filter((part) => part !== "")
        .join(" ")}
    >
      {loading ? (
        <span className="inline-flex" aria-hidden="true">
          <Spinner label="Working" />
        </span>
      ) : (
        children
      )}
    </HeadlessButton>
  );
}
