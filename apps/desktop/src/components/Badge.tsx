import type { ReactNode } from "react";

export type BadgeTone =
  "neutral" | "accent" | "success" | "warning" | "danger" | "muted" | "merged";

const tones: Record<BadgeTone, string> = {
  neutral: "bg-[var(--surface-hover)] text-[var(--text)]",
  accent: "bg-[var(--active-bg)] text-[var(--active)]",
  success: "bg-[var(--done-bg)] text-[var(--done)]",
  warning: "bg-[var(--needs-you-bg)] text-[var(--needs-you)]",
  danger: "bg-[var(--danger-bg)] text-[var(--danger)]",
  muted: "bg-[var(--snoozed-bg)] text-[var(--text-muted)]",
  merged: "bg-[var(--merged-bg)] text-[var(--merged)]",
};

/** A compact status label with a semantic tone. */
export function Badge({
  tone = "neutral",
  children,
  title,
  className = "",
}: {
  tone?: BadgeTone;
  children: ReactNode;
  title?: string;
  /** Extra classes, for a parent layout that needs the badge to shrink. */
  className?: string;
}) {
  return (
    <span
      className={`inline-flex h-5 shrink-0 items-center gap-1 rounded-full px-2 text-[11.5px] font-medium whitespace-nowrap ${tones[tone]} ${className}`}
      title={title}
    >
      {children}
    </span>
  );
}
