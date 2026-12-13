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
