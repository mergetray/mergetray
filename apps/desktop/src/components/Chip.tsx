import type { ReactNode } from "react";

type ChipTone = "neutral" | "accent";

const tones: Record<ChipTone, string> = {
  neutral: "border-[var(--border)] bg-[var(--surface-muted)] text-[var(--text-muted)]",
  accent: "border-[var(--active-bg)] bg-[var(--active-bg)] text-[var(--active)]",
};

/** A compact pill for counts, labels, filters, and stream links. */
export function Chip({
  children,
  tone = "neutral",
  className,
  title,
}: {
  children: ReactNode;
  tone?: ChipTone;
  className?: string;
  title?: string;
}) {
  return (
    <span
      className={`inline-flex h-5 max-w-full shrink-0 items-center gap-1 rounded-full border border-solid px-1.5 text-[11px] font-medium whitespace-nowrap [font-variant-numeric:tabular-nums] [&_svg]:size-3 ${tones[tone]} ${className ?? ""}`}
      title={title}
    >
      {children}
    </span>
  );
}
