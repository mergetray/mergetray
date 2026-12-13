import { createElement, type HTMLAttributes } from "react";

interface EyebrowProps extends HTMLAttributes<HTMLElement> {
  as?: "span" | "p" | "div";
}

/** A small uppercase label above a section or value. */
export function Eyebrow({ as = "span", className, ...rest }: EyebrowProps) {
  return createElement(as, {
    ...rest,
    className: [
      "text-[11px] font-semibold text-[var(--text-muted)] tracking-[0.08em] uppercase",
      className ?? "",
    ]
      .filter(Boolean)
      .join(" "),
  });
}
