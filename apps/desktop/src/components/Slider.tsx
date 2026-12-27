import { Input } from "@headlessui/react";
import { useState } from "react";

interface SliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step: number;
  disabled: boolean;
  format: (value: number) => string;
  onChange: (value: number) => void;
}

export function Slider({ label, value, min, max, step, disabled, format, onChange }: SliderProps) {
  const [draft, setDraft] = useState<number | null>(null);
  const current = draft ?? value;
  return (
    <div className="flex items-center gap-3">
      <Input
        type="range"
        aria-label={label}
        aria-valuetext={format(current)}
        min={min}
        max={max}
        step={step}
        value={current}
        aria-disabled={disabled}
        tabIndex={disabled ? -1 : 0}
        className="min-w-0 flex-1 accent-[var(--primary)] focus-visible:outline-[var(--focus)] aria-disabled:pointer-events-none aria-disabled:opacity-50"
        onChange={(event) => {
          const next = event.currentTarget.valueAsNumber;
          if (!disabled) setDraft(next === value ? null : next);
        }}
        ref={(input: HTMLInputElement | null) => {
          if (!input) return;
          // React's onChange fires at every step. Native change commits the drag.
          input.onchange = () => {
            setDraft(null);
            if (!disabled && input.valueAsNumber !== value) onChange(input.valueAsNumber);
          };
        }}
      />
      <span className="w-12 text-right tabular-nums">{format(current)}</span>
    </div>
  );
}
