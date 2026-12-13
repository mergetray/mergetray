import { useEffect, useState } from "react";

/**
 * For a page's `.sticky-head`: marks it `data-scrolled` while the page under
 * it is scrolled, which fades in the shadow below its tabs. Returns a ref
 * callback, so it attaches whenever the head appears, even after a loading
 * state.
 */
export function useScrolledHead() {
  const [element, setElement] = useState<HTMLDivElement | null>(null);
  useEffect(() => {
    const scroller = element?.closest<HTMLElement>(".main-body");
    if (!element || !scroller) return;
    const update = () => {
      element.toggleAttribute("data-scrolled", scroller.scrollTop > 0);
    };
    update();
    scroller.addEventListener("scroll", update, { passive: true });
    return () => {
      scroller.removeEventListener("scroll", update);
    };
  }, [element]);
  return setElement;
}
