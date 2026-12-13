/**
 * The navigation bridge in the browser mock's preview page: it reports the
 * page's address to the Build & Preview tab and follows the tab's Back,
 * Forward and Reload. The desktop app shows previews in a native view, which
 * needs none of this.
 *
 * It runs inside the page, injected as source text, so it must not use
 * anything else from this module.
 */
export function mockPreviewBridge(): void {
  if (window === window.top || window.parent !== window.top) return;
  if (!["http:", "https:", "data:"].includes(location.protocol)) return;

  const report = () => {
    window.parent.postMessage({ type: "mergetray-preview-location", url: location.href }, "*");
  };
  window.addEventListener("message", (event) => {
    const data: unknown = event.data;
    if (event.source !== window.parent || typeof data !== "object" || data === null) return;
    if (!("type" in data)) return;
    if (data.type === "mergetray-preview-read") report();
    else if (data.type === "mergetray-preview-reload") location.reload();
    else if (data.type === "mergetray-preview-back") history.back();
    else if (data.type === "mergetray-preview-forward") history.forward();
  });
  const pushState = history.pushState.bind(history);
  const replaceState = history.replaceState.bind(history);
  history.pushState = (...args: Parameters<History["pushState"]>) => {
    pushState(...args);
    report();
  };
  history.replaceState = (...args: Parameters<History["replaceState"]>) => {
    replaceState(...args);
    report();
  };
  window.addEventListener("DOMContentLoaded", report);
  window.addEventListener("popstate", report);
  window.addEventListener("hashchange", report);
}
