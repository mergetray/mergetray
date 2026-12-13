import type { ReactNode } from "react";

interface EmptyStateProps {
  icon?: ReactNode;
  title: string;
  description?: ReactNode;
  size?: "inline" | "panel" | "page";
  className?: string;
  children?: ReactNode;
}

const sizes = {
  inline: "gap-0.5 text-xs text-[var(--text-faint)]",
  panel:
    "gap-2 rounded-[var(--radius-large)] border border-dashed border-[var(--border-strong)] p-[18px] text-[13px] text-[var(--text)]",
  page: "gap-3 pt-[120px] pb-20 text-[var(--text)]",
};

/** A consistent empty message with optional context and a next action. */
export function EmptyState({
  icon,
  title,
  description,
  size = "inline",
  className,
  children,
}: EmptyStateProps) {
  return (
    <div className={["flex flex-col items-start", sizes[size], className ?? ""].join(" ")}>
      {icon && <span className="text-[var(--text-muted)] [&_svg]:size-5">{icon}</span>}
      {size === "page" ? (
        <h1 className="text-[28px] font-semibold tracking-[-0.02em]">{title}</h1>
      ) : (
        <p className={size === "panel" ? "font-medium" : ""}>{title}</p>
      )}
      {description && <div className="text-[var(--text-muted)]">{description}</div>}
      {children}
    </div>
  );
}
