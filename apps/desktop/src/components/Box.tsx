import { createElement, type HTMLAttributes, type ReactNode } from "react";

type BoxVariant = "outline" | "sunken";
type BoxPadding = "none" | "standard";

interface BoxProps extends HTMLAttributes<HTMLElement> {
  as?: "div" | "section" | "ul" | "li";
  variant?: BoxVariant;
  padding?: BoxPadding;
  children: ReactNode;
}

const variants: Record<BoxVariant, string> = {
  outline: "border border-solid border-[var(--border)] bg-[var(--surface)]",
  sunken: "border border-solid border-[var(--border)] bg-[var(--surface-muted)]",
};
const paddings: Record<BoxPadding, string> = {
  none: "p-0",
  standard: "px-[18px] py-4",
};

/** A card surface with shared spacing and appearance. */
export function Box({
  as = "div",
  variant = "outline",
  padding = "standard",
  className,
  children,
  ...rest
}: BoxProps) {
  const classes = [
    "flex flex-col gap-3 rounded-[var(--radius-large)]",
    variants[variant],
    paddings[padding],
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");
  return createElement(as, { ...rest, className: classes }, children);
}

/** A row for a card icon, title, and actions. */
export function BoxHeader({ children, className, ...rest }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      {...rest}
      className={[
        "flex items-center gap-3 [&>svg]:shrink-0 [&>svg]:text-[var(--text-muted)]",
        className ?? "",
      ].join(" ")}
    >
      {children}
    </div>
  );
}

/** A flexible column for a card heading and supporting text. */
export function BoxTitle({ children, className, ...rest }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div {...rest} className={["flex min-w-0 flex-1 flex-col", className ?? ""].join(" ")}>
      {children}
    </div>
  );
}

/** Actions below a card's content, wrapping in narrow panes. */
export function BoxActions({ children }: { children: ReactNode }) {
  return <div className="row wrap">{children}</div>;
}

/** Muted supporting text at the end of a card. */
export function BoxFootnote({
  children,
  className,
  ...rest
}: HTMLAttributes<HTMLParagraphElement>) {
  return (
    <p {...rest} className={["text-xs text-[var(--text-muted)]", className ?? ""].join(" ")}>
      {children}
    </p>
  );
}
