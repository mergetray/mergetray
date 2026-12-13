import type { ReactNode } from "react";

/**
 * One group of settings: its name and a short description in a left column a
 * third wide, its controls on the right. A line across both columns
 * separates it from the section above.
 */
export function SettingsGroup({
  id,
  title,
  description,
  children,
}: {
  /** The heading's id, which names the section for assistive technology. */
  id: string;
  title: string;
  description?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section aria-labelledby={id} className="settings-section">
      <div className="settings-section-intro">
        <h2 id={id}>{title}</h2>
        {description !== undefined && <p>{description}</p>}
      </div>
      <div className="settings-section-body">{children}</div>
    </section>
  );
}
