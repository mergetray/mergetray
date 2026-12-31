/**
 * Whether `element`, or its content, is what's on top at (`x`, `y`) in the main window,
 * rather than something covering it, such as Dingus's panel floating over the app. The page
 * behind showing through counts as the element. The main window's points say nothing about an
 * element in an undocked panel window, so there it is always on top.
 */
export function onTopAt(element: Element, x: number, y: number): boolean {
  if (element.ownerDocument !== document) return true;
  const top = document.elementFromPoint(x, y);
  return top === null || element.contains(top) || top.contains(element);
}

/**
 * Whether files dragged from Finder to (`x`, `y`) in the main window are over
 * the visible part of `element`. The window reports drags in its own
 * coordinates, so an element in an undocked panel window never matches. The
 * part of `element` scrolled out of its `.stream-tab-scroll` area doesn't
 * count: other panels lie there. Nor does a part something else covers, such
 * as Dingus's panel floating over the app: the drop is that one's. An element
 * with no box (hidden) never matches.
 */
export function fileDropOn(element: Element, x: number, y: number): boolean {
  if (element.ownerDocument !== document) return false;
  const inside = (box: DOMRect) =>
    x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  const own = element.getBoundingClientRect();
  if (own.width === 0 && own.height === 0) return false;
  if (!inside(own)) return false;
  const scroll = element.closest(".stream-tab-scroll");
  if (scroll !== null && !inside(scroll.getBoundingClientRect())) return false;
  return onTopAt(element, x, y);
}
