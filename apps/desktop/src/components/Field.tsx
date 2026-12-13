import { Description, Field as HeadlessField, Label } from "@headlessui/react";
import { createContext, useContext, type ReactNode } from "react";

const FieldState = createContext({ inField: false, invalid: false, required: false });

export function useFieldState() {
  return useContext(FieldState);
}

interface FieldProps {
  label: string;
  help?: string;
  error?: string;
  required?: boolean;
  optional?: boolean;
  children: ReactNode;
  className?: string;
}

/** A labeled control with associated help and error text. */
export function Field({
  label,
  help,
  error,
  required = false,
  optional = false,
  children,
  className,
}: FieldProps) {
  return (
    <HeadlessField
      className={["flex min-w-0 flex-1 flex-col gap-1", className ?? ""].filter(Boolean).join(" ")}
    >
      <FieldState.Provider value={{ inField: true, invalid: Boolean(error), required }}>
        <Label className="font-medium">
          {label}
          {required && <span aria-hidden="true"> *</span>}
          {optional && <span className="font-normal text-[var(--text-muted)]"> optional</span>}
        </Label>
        {children}
        {help && <Description className="text-[var(--text-muted)]">{help}</Description>}
        {error && <Description className="text-[var(--danger)]">{error}</Description>}
      </FieldState.Provider>
    </HeadlessField>
  );
}
