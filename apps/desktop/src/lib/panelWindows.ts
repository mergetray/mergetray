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

/**
 * The smallest undocked window that's usable, in points. Rust holds windows
 * to the same minimum (`panel_window.rs`).
 */
export const MIN_PANEL_WINDOW_WIDTH = 240;
export const MIN_PANEL_WINDOW_HEIGHT = 160;
/** The size a window opens at when its own is missing or too small. */
export const DEFAULT_PANEL_WINDOW_WIDTH = 640;
export const DEFAULT_PANEL_WINDOW_HEIGHT = 480;

/**
 * The size to open or save an undocked window at: `width` and `height`, or
 * the default when either is missing or too small (a panel that was hidden
 * or collapsed when it was undocked, or a window that had no size when it
 * was saved), so a window never opens too small to see.
 */
export function panelWindowSize(
  width: number | undefined,
  height: number | undefined,
): { width: number; height: number } {
  const usable =
    width !== undefined &&
    height !== undefined &&
    Number.isFinite(width) &&
    Number.isFinite(height) &&
    width >= MIN_PANEL_WINDOW_WIDTH &&
    height >= MIN_PANEL_WINDOW_HEIGHT;
  return usable
    ? { width, height }
    : { width: DEFAULT_PANEL_WINDOW_WIDTH, height: DEFAULT_PANEL_WINDOW_HEIGHT };
}
