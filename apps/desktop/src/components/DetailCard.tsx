import type { ReactNode } from "react";

import type { BadgeTone } from "./Badge";

/**
 * One thing a stream has, such as its pull request, worktree, or a linked
 * issue. A header says what it is, then body parts and actions follow,
 * divided by hairlines. Dashed for something that doesn't exist yet.
 */
export function DetailCard({
  id,
  dashed = false,
  children,
}: {
  id?: string;
  dashed?: boolean;
  children: ReactNode;
}) {
  return (
    <article id={id} className={dashed ? "detail-card detail-card-dashed" : "detail-card"}>
      {children}
    </article>
  );
}

/**
 * The card's identity: a kicker line (an icon in the card's tone, a short
 * reference, and a status badge on the right), the title, and quiet facts
 * that wrap as whole items.
 */
export function DetailCardHeader({
  icon,
  iconLabel,
  tone = "muted",
  kicker,
  badge,
  title,
  meta,
}: {
  icon: ReactNode;
  /** Names what the icon shows, as a tooltip, when nothing else on the card does. */
  iconLabel?: string;
  tone?: BadgeTone;
  kicker: ReactNode;
  badge?: ReactNode;
  title?: ReactNode;
  meta?: ReactNode;
}) {
  return (
    <header className="detail-card-head">
      <div className="detail-card-kicker">
        <span
          className="detail-tone-icon"
          data-tone={tone}
          {...(iconLabel === undefined
            ? {}
            : { title: iconLabel, role: "img", "aria-label": iconLabel })}
        >
          {icon}
        </span>
        <span className="detail-card-kicker-text">{kicker}</span>
        {badge}
      </div>
      {title !== undefined && <div className="detail-card-title">{title}</div>}
      {meta !== undefined && <div className="detail-card-meta">{meta}</div>}
    </header>
  );
}

/** A part of the card below its header. */
export function DetailCardBody({ children }: { children: ReactNode }) {
  return <div className="detail-card-body">{children}</div>;
}

/** The card's buttons. They wrap as whole buttons and stretch to fill the row when the pane is narrow. */
export function DetailCardActions({ children }: { children: ReactNode }) {
  return <div className="detail-card-actions">{children}</div>;
}
