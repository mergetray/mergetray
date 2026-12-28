const DIALOG = '[role="dialog"], [aria-modal="true"]';

export function closestDialog(target: Element | null): HTMLElement | null {
  return target?.closest<HTMLElement>(DIALOG) ?? null;
}

export function openDialog(): HTMLElement | null {
  return closestDialog(document.activeElement) ?? document.querySelector<HTMLElement>(DIALOG);
}

export function isContentEditableTarget(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && target.isContentEditable;
}

export function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    (target.closest("input, textarea, select") !== null || isContentEditableTarget(target))
  );
}

/** Whether keys pressed at `target` type: a text field, editable text, or a terminal. */
export function isTypingTarget(target: EventTarget | null): boolean {
  return (
    isEditableTarget(target) || (target instanceof Element && target.closest(".xterm") !== null)
  );
}
