import type { ReactNode } from "react";

import { Button } from "./Button";
import { Chip } from "./Chip";

/**
 * A group in the stream's Details pane: a small uppercase heading with an
 * optional count and freshness note, the section's own actions on the same
 * line, then its content. Sections are divided by hairlines.
 */
export function StreamSection({
  title,
  id,
  count,
  meta,
  actions,
  children,
}: {
  /** Leave out for a section that needs no heading, like the summary at the top. */
  title?: ReactNode;
  id?: string;
  count?: number;
  /** Quiet supporting text beside the heading, such as when it was last checked. */
  meta?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="detail-section" id={id}>
      {title !== undefined && (
        <header className="detail-section-header">
          <h2 className="detail-section-title">
            {title}
            {count !== undefined && count > 0 && <Chip>{count}</Chip>}
          </h2>
          {meta !== undefined && <span className="detail-section-meta">{meta}</span>}
          {actions !== undefined && <div className="detail-section-actions">{actions}</div>}
        </header>
      )}
      {children}
    </section>
  );
}

/** A quiet button in a section heading. Its label hides when the pane is very narrow. */
export function SectionAction({
  icon,
  title,
  disabled = false,
  onClick,
  children,
}: {
  icon: ReactNode;
  title?: string;
  disabled?: boolean;
  onClick: () => void;
  children: string;
}) {
  return (
    <Button
      variant="ghost"
      size="compact"
      className="detail-section-action"
      title={title ?? children}
      disabled={disabled}
      iconLeft={icon}
      onClick={onClick}
    >
      <span className="detail-section-action-label">{children}</span>
    </Button>
  );
}
