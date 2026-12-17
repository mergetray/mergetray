/**
 * `?demo`: the app embedded on the website (apps/website/how-it-works.js), on
 * the browser mock. It's a picture of a stream at work, so it leaves out
 * controls a viewer can't use and the browser preview's notice. Styles that
 * only apply there hang off `.website-demo` on the root element.
 *
 * `?demo=plan` is the planning beat's scene: only the Sessions and Context
 * panels, and a message the page plays when it scrolls into view.
 * `?demo=review` is the review beat's: Sessions and Code, where an agent
 * review leaves comments and another agent addresses them.
 * `?demo=workflow` is the workflows beat's: only the Workflow panel, with a
 * Semi-automatic run going round its steps.
 */
const params = typeof window === "undefined" ? null : new URLSearchParams(window.location.search);

export const WEBSITE_DEMO = params?.has("demo") ?? false;

const scene = params?.get("demo");
export const DEMO_SCENE: "stream" | "plan" | "build" | "review" | "pr" | "workflow" =
  scene === "plan" ||
  scene === "build" ||
  scene === "review" ||
  scene === "pr" ||
  scene === "workflow"
    ? scene
    : "stream";

if (WEBSITE_DEMO)
  document.documentElement.classList.add("website-demo", `website-demo-${DEMO_SCENE}`);

if (WEBSITE_DEMO) {
  // The app focuses things itself (a composer on open). Embedded, that must not
  // scroll the website around it, so focusing never scrolls.
  const focus: unknown = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "focus")?.value;
  if (typeof focus === "function")
    HTMLElement.prototype.focus = function focusInPlace(this: HTMLElement, options?: FocusOptions) {
      Reflect.apply(focus, this, [{ ...options, preventScroll: true }]);
    };
}

if (WEBSITE_DEMO && window.parent !== window) {
  // The website can't see the pointer over this frame, so the app tells it
  // (at most once a frame), for the glow around the cards.
  let frame = 0;
  let at = { x: 0, y: 0 };
  window.addEventListener(
    "pointermove",
    (event) => {
      if (event.pointerType === "touch") return;
      at = { x: event.clientX, y: event.clientY };
      if (frame !== 0) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        window.parent.postMessage({ type: "mergetray-demo:pointer", ...at }, "*");
      });
    },
    { passive: true },
  );
}

if (WEBSITE_DEMO && window.parent !== window) {
  // The app scrolls things into view (the line Code is typing). Embedded, that
  // must move only the panel it's in, never the website around the frame.
  Element.prototype.scrollIntoView = function scrollPanelOnly(this: Element) {
    let box = this.parentElement;
    while (
      box !== null &&
      !(
        box.scrollHeight > box.clientHeight && /(auto|scroll)/.test(getComputedStyle(box).overflowY)
      )
    )
      box = box.parentElement;
    if (box === null) return;
    const item = this.getBoundingClientRect();
    const view = box.getBoundingClientRect();
    if (item.top < view.top) box.scrollTop -= view.top - item.top;
    else if (item.bottom > view.bottom) box.scrollTop += item.bottom - view.bottom;
  };
}
