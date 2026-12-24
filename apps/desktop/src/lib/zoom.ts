import type { ZoomStep } from "../api/backend";

interface ZoomKey {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
}

/**
 * The zoom step a key press asks for that the View menu can't catch itself.
 * Its Zoom In item is ⌘=, and menu shortcuts name physical keys, so ⌘+ (⌘⇧=,
 * or its own key on other layouts) comes here. ⌘=, ⌘-, and ⌘0 are the menu's.
 */
export function zoomStepForKey(event: ZoomKey): ZoomStep | null {
  if (!event.metaKey || event.ctrlKey || event.altKey) return null;
  return event.key === "+" ? "in" : null;
}

/**
 * The zoom level in an `--app-zoom` value, or 1 when it's unset or not a
 * usable level. Rust sets it before the page runs (`zoom.rs` `style_script`),
 * so the interface starts from it instead of jumping once it asks.
 */
export function parseAppZoom(value: string): number {
  const level = Number.parseFloat(value);
  return Number.isFinite(level) && level > 0 ? level : 1;
}

/**
 * Listens in `view` (the main window, or an undocked panel's) for ⌘+ and
 * asks for the step. Returns a function that stops listening.
 */
export function listenForZoomKeys(
  view: Window & typeof globalThis,
  zoom: (step: ZoomStep) => void,
): () => void {
  const listener = (event: Event) => {
    // An undocked panel's window has its own `KeyboardEvent`.
    if (!(event instanceof view.KeyboardEvent)) return;
    const step = zoomStepForKey(event);
    if (step === null) return;
    event.preventDefault();
    zoom(step);
  };
  view.addEventListener("keydown", listener, true);
  return () => {
    view.removeEventListener("keydown", listener, true);
  };
}
