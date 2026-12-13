interface SpinnerProps {
  size?: "micro" | "compact" | "standard";
  label: string;
  tone?: "muted" | "context";
}

const sizes = { micro: 20, compact: 24, standard: 28 };

const tones = {
  muted: "text-[var(--text-muted)]",
  context: "text-[var(--tone)]",
};

/** An accessible loading indicator sized to the shared control heights. */
export function Spinner({ size = "standard", label, tone = "muted" }: SpinnerProps) {
  return (
    <svg
      role="status"
      aria-label={label}
      viewBox="0 0 20 20"
      width={sizes[size]}
      height={sizes[size]}
      className={`shrink-0 animate-spin motion-reduce:animate-none ${tones[tone]}`}
    >
      <circle
        cx="10"
        cy="10"
        r="7"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeDasharray="11 44"
      />
    </svg>
  );
}
