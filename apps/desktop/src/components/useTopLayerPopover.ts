import { useLayoutEffect, type RefObject } from "react";

/** Position an open popover in the top layer beside its trigger.
 *
 *  The panel stays in the DOM where it's rendered, often inside a header that's a
 *  "deep" window drag region, so it opts out: pressing or double-clicking its
 *  padding, headings, or separators must not drag or zoom the window. */
export function useTopLayerPopover(
  buttonRef: RefObject<HTMLElement | null>,
  panelRef: RefObject<HTMLElement | null>,
  open: boolean,
  align: "start" | "end" = "start",
  minWidth = 0,
) {
  useLayoutEffect(() => {
    const panel = panelRef.current;
    const button = buttonRef.current;
    if (!open || panel === null || button === null) return;
    panel.setAttribute("data-tauri-drag-region", "false");

    const place = () => {
      if (!panel.matches(":popover-open")) panel.showPopover();
      const rect = button.getBoundingClientRect();
      panel.style.minWidth = `${String(Math.max(rect.width, minWidth))}px`;
      const gap = 4;
      const height = panel.offsetHeight;
      const below = rect.bottom + gap;
      const top =
        below + height <= window.innerHeight - 8 ? below : Math.max(8, rect.top - height - gap);
      const edge = align === "end" ? rect.right - panel.offsetWidth : rect.left;
      const left = Math.min(Math.max(8, edge), window.innerWidth - panel.offsetWidth - 8);
      panel.style.top = `${String(top)}px`;
      panel.style.left = `${String(left)}px`;
    };

    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
      if (panel.isConnected && panel.matches(":popover-open")) panel.hidePopover();
    };
  }, [buttonRef, panelRef, open, align, minWidth]);
}
