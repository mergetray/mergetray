/**
 * Whether files dragged from Finder to (`x`, `y`) in the main window are over
 * the visible part of `element`. The window reports drags in its own
 * coordinates, so an element in an undocked panel window never matches. The
 * part of `element` scrolled out of its `.stream-tab-scroll` area doesn't
 * count: other panels lie there.
 */
export function fileDropOn(element: Element, x: number, y: number): boolean {
  if (element.ownerDocument !== document) return false;
  const inside = (box: DOMRect) =>
    x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  const scroll = element.closest(".stream-tab-scroll");
  return (
    inside(element.getBoundingClientRect()) &&
    (scroll === null || inside(scroll.getBoundingClientRect()))
  );
}
