/**
 * The app's windows by label, as Rust knows them: `main`, and one
 * `panel-<id>` for each undocked panel window. Undocked windows run on the
 * main window's JavaScript, so a panel finds its window from its document.
 */
const labels = new WeakMap<Window, string>();

export const MAIN_WINDOW = "main";

/** A new id for an undocked panel window; Rust labels it `panel-<id>`. */
export function newPanelWindowId(): string {
  return crypto.randomUUID();
}

/** The label Rust gives the window opened with `id`. */
export function panelWindowLabel(id: string): string {
  return `panel-${id}`;
}

export function rememberPanelWindow(panelWindow: Window, id: string): void {
  labels.set(panelWindow, panelWindowLabel(id));
}

/** The label of the window showing `doc`. */
export function windowLabelOf(doc: Document): string {
  const view = doc.defaultView;
  if (view === null || view === window) return MAIN_WINDOW;
  return labels.get(view) ?? MAIN_WINDOW;
}
