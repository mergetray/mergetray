import type { ReactNode } from "react";

/** A row of fields that share the available width. */
export function FieldRow({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={`flex gap-3 ${className ?? ""}`}>{children}</div>;
}
