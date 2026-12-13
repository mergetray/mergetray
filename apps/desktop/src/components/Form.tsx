import type { ReactNode } from "react";

/** Vertical spacing for a group of form fields. */
export function Form({ children }: { children: ReactNode }) {
  return <div className="flex flex-col gap-3">{children}</div>;
}
