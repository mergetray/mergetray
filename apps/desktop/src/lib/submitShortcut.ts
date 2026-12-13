import { openDialog } from "./keyboardTargets";
import type { KeyboardEvent as ReactKeyboardEvent } from "react";

/**
 * ⌘↩ (Ctrl+Enter elsewhere) does the main action wherever you're typing:
 * in a dialog, its primary button; otherwise, the form around the focus.
 * Disabled buttons stay disabled, so an incomplete form does nothing.
 */
export function handleSubmitShortcut(event: KeyboardEvent): void {
  if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey) || event.isComposing) return;
  const focus = document.activeElement;
  const dialog = openDialog();
  const button =
    dialog?.querySelector<HTMLButtonElement>("[data-modal-footer] [data-variant='solid']") ??
    submitButtonOf(focus?.closest("form") ?? null);
  if (!button) return;
  event.preventDefault();
  button.click();
}

function submitButtonOf(form: HTMLFormElement | null): HTMLButtonElement | null {
  if (!form) return null;
  for (const element of Array.from(form.elements)) {
    if (element instanceof HTMLButtonElement && element.type === "submit") return element;
  }
  return null;
}

/** Plain Enter submits a composer; Shift+Enter keeps a newline. */
export function submitOnEnter(event: ReactKeyboardEvent<HTMLTextAreaElement>): void {
  if (
    event.key !== "Enter" ||
    event.shiftKey ||
    event.metaKey ||
    event.ctrlKey ||
    event.altKey ||
    event.nativeEvent.isComposing
  )
    return;
  event.preventDefault();
  submitButtonOf(event.currentTarget.form)?.click();
}
