/**
 * Vimium mode: ⌘; labels everything you can click, and typing a label
 * clicks it (or focuses it, for a field or a terminal). This file finds the
 * targets and makes the labels; `components/VimiumMode.tsx` shows them.
 */

/** The keys labels are made of: Vimium's default, home row first. */
export const HINT_KEYS = "sadfjklewcmpgh";

/**
 * `count` labels, none a prefix of another, so typing one never waits for
 * more keys. Short labels come first; they grow a key only when they must.
 */
export function hintLabels(count: number): string[] {
  if (count <= 0) return [];
  const labels = [""];
  // Each pass replaces the shortest label with one label per key.
  while (labels.length < count || labels[0] === "") {
    const shortest = labels.shift() ?? "";
    for (const key of HINT_KEYS) labels.push(shortest + key);
  }
  return labels.slice(0, count);
}

/** Elements a click or focus does something with. */
const INTERACTIVE = [
  "a[href]",
  "button",
  "input:not([type=hidden])",
  "select",
  "textarea",
  "summary",
  "[contenteditable]:not([contenteditable=false])",
  "[role=button]",
  "[role=checkbox]",
  "[role=link]",
  "[role=menuitem]",
  "[role=option]",
  "[role=switch]",
  "[role=tab]",
  "[tabindex]:not([tabindex='-1'])",
  // A terminal is one target; its own parts (the hidden textarea) aren't.
  ".xterm",
].join(", ");

/**
 * The elements under `root` that can take a label: interactive, enabled,
 * and visible on screen, not covered by something else.
 */
export function hintTargets(root: ParentNode): HTMLElement[] {
  const targets: HTMLElement[] = [];
  for (const element of root.querySelectorAll<HTMLElement>(INTERACTIVE)) {
    const terminal = element.closest(".xterm");
    if (terminal !== null && terminal !== element) continue;
    if (element.closest("[data-vimium-ignore]") !== null) continue;
    if (element.matches(":disabled, [aria-disabled=true]")) continue;
    if (isOnScreen(element)) targets.push(element);
  }
  return targets;
}

/** Whether the middle of the element's visible part shows the element itself. */
function isOnScreen(element: HTMLElement): boolean {
  const box = element.getBoundingClientRect();
  const left = Math.max(box.left, 0);
  const right = Math.min(box.right, window.innerWidth);
  const top = Math.max(box.top, 0);
  const bottom = Math.min(box.bottom, window.innerHeight);
  if (right <= left || bottom <= top) return false;
  const hit = document.elementFromPoint((left + right) / 2, (top + bottom) / 2);
  if (hit === null) return false;
  // A checkbox styled through its label shows the label instead.
  return element.contains(hit) || (hit instanceof HTMLLabelElement && hit.control === element);
}

/** Input types you type into, rather than click. */
const CLICKED_INPUTS = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "image",
  "radio",
  "range",
  "reset",
  "submit",
]);

/** Do what choosing the element's label means: focus a field or a terminal, click anything else. */
export function activateHint(element: HTMLElement): void {
  if (element.classList.contains("xterm")) {
    element.querySelector<HTMLElement>(".xterm-helper-textarea")?.focus();
    return;
  }
  const typedInto =
    element instanceof HTMLTextAreaElement ||
    element instanceof HTMLSelectElement ||
    (element instanceof HTMLInputElement && !CLICKED_INPUTS.has(element.type)) ||
    element.isContentEditable;
  if (typedInto) element.focus();
  else element.click();
}
