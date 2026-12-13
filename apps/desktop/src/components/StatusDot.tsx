import type { CSSProperties } from "react";

import type { BadgeTone } from "./Badge";

interface StatusDotProps {
  tone: BadgeTone;
  pulse?: boolean;
}

type StatusDotStyle = CSSProperties & { "--status-dot-color": string };

const tones: Record<BadgeTone, string> = {
  neutral: "bg-[var(--text)]",
  accent: "bg-[var(--active)]",
  success: "bg-[var(--done)]",
  warning: "bg-[var(--needs-you)]",
  danger: "bg-[var(--danger)]",
  muted: "bg-transparent shadow-[inset_0_0_0_1.5px_var(--snoozed)]",
  merged: "bg-[var(--merged)]",
};

const toneColors: Record<BadgeTone, string> = {
  neutral: "var(--text)",
  accent: "var(--active)",
  success: "var(--done)",
  warning: "var(--needs-you)",
  danger: "var(--danger)",
  muted: "var(--snoozed)",
  merged: "var(--merged)",
};

/** A small decorative status marker. */
export function StatusDot({ tone, pulse = false }: StatusDotProps) {
  const style: StatusDotStyle = { "--status-dot-color": toneColors[tone] };
  return (
    <span
      className={`inline-block size-[7px] shrink-0 rounded-full ${tones[tone]} ${pulse ? "status-dot-pulse" : ""}`}
      style={style}
      aria-hidden
    />
  );
}

/** A dot-sized spinner for work in motion. Omit the label when visible text beside it already says the same thing. */
export function StatusSpinner({ label }: { label?: string }) {
  const a11y = label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label };
  return (
    <svg
      {...a11y}
      viewBox="0 0 12 12"
      width={11}
      height={11}
      className="shrink-0 animate-spin text-[var(--text-muted)] motion-reduce:animate-none"
    >
      <circle
        cx="6"
        cy="6"
        r="4.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        opacity="0.25"
      />
      <circle
        cx="6"
        cy="6"
        r="4.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeDasharray="8 21"
      />
    </svg>
  );
}
