import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { openDialog } from "../lib/keyboardTargets";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";

import { activateHint, HINT_KEYS, hintLabels, hintTargets } from "../lib/vimium";

interface Hint {
  label: string;
  element: HTMLElement;
  left: number;
  top: number;
}

interface Hints {
  hints: Hint[];
  /** The label keys typed so far. */
  typed: string;
  /** Where the labels render: an open dialog (the rest of the page is inert), or the body. */
  container: HTMLElement;
}

/** Keys that only modify another key; pressing ⌘ to reach ⌘; mustn't cancel. */
const MODIFIERS = new Set(["Alt", "CapsLock", "Control", "Meta", "Shift"]);

function isToggle(event: KeyboardEvent): boolean {
  return event.key === ";" && event.metaKey && !event.ctrlKey && !event.altKey;
}

function findHints(): Hints | null {
  const container = openDialog() ?? document.body;
  const targets = hintTargets(container);
  if (targets.length === 0) return null;
  const labels = hintLabels(targets.length);
  const hints = targets.flatMap((element, index) => {
    const label = labels[index];
    if (label === undefined) return [];
    const box = element.getBoundingClientRect();
    return [{ label, element, left: Math.max(box.left, 0), top: Math.max(box.top, 0) }];
  });
  return { hints, typed: "", container };
}

/**
 * Vimium mode. ⌘; labels everything on screen you can click; type a label
 * to click it. Esc, ⌘; again, a click, or scrolling cancels. The key
 * listener runs in the capture phase so it sees keys before a focused
 * terminal or field does.
 */
export function VimiumMode() {
  const [shown, setShown] = useState<Hints | null>(null);

  useGlobalKeydown(
    (event) => {
      const swallow = (event: KeyboardEvent) => {
        event.preventDefault();
        event.stopPropagation();
      };
      if (event.isComposing) return;
      if (shown === null) {
        if (!isToggle(event)) return;
        swallow(event);
        setShown(findHints());
        return;
      }
      if (MODIFIERS.has(event.key)) return;
      // Other shortcuts (⌘W, ⌘Q) cancel and go through.
      if ((event.metaKey || event.ctrlKey || event.altKey) && !isToggle(event)) {
        setShown(null);
        return;
      }
      swallow(event);
      if (isToggle(event) || event.key === "Escape") {
        setShown(null);
        return;
      }
      if (event.key === "Backspace") {
        setShown({ ...shown, typed: shown.typed.slice(0, -1) });
        return;
      }
      const key = event.key.toLowerCase();
      if (key.length !== 1 || !HINT_KEYS.includes(key)) return;
      const typed = shown.typed + key;
      const matching = shown.hints.filter((hint) => hint.label.startsWith(typed));
      if (matching.length === 0) return;
      const chosen = matching.find((hint) => hint.label === typed);
      if (chosen === undefined) {
        setShown({ ...shown, typed });
        return;
      }
      setShown(null);
      activateHint(chosen.element);
    },
    { capture: true },
  );

  // Labels mark where things were; anything that moves them cancels.
  useEffect(() => {
    if (shown === null) return;
    const cancel = () => {
      setShown(null);
    };
    const options = { capture: true, passive: true };
    window.addEventListener("pointerdown", cancel, options);
    window.addEventListener("wheel", cancel, options);
    window.addEventListener("scroll", cancel, options);
    window.addEventListener("resize", cancel);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("pointerdown", cancel, options);
      window.removeEventListener("wheel", cancel, options);
      window.removeEventListener("scroll", cancel, options);
      window.removeEventListener("resize", cancel);
      window.removeEventListener("blur", cancel);
    };
  }, [shown]);

  if (shown === null) return null;
  return createPortal(
    <div className="vimium-hints" aria-hidden>
      {shown.hints
        .filter((hint) => hint.label.startsWith(shown.typed))
        .map((hint) => (
          <span key={hint.label} className="vimium-hint" style={{ left: hint.left, top: hint.top }}>
            <span className="vimium-hint-typed">{shown.typed}</span>
            {hint.label.slice(shown.typed.length)}
          </span>
        ))}
    </div>,
    shown.container,
  );
}
