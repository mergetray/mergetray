import { actionFeedback } from "./actionFeedback";
import type { Backend } from "./backend";
import { tauriBackend } from "./tauri";

/**
 * Inside the desktop app this is the Rust core. In a plain browser during
 * development (`pnpm dev:web`), and in the website's demo (`--mode demo`), it
 * lazily loads an in-memory mock, so production desktop bundles never ship or
 * eagerly seed the mock backend.
 */
const driver: Backend =
  "__TAURI_INTERNALS__" in window
    ? tauriBackend
    : import.meta.env.DEV || import.meta.env.MODE === "demo"
      ? (await import("./mock")).mockBackend
      : tauriBackend;

function openWithFeedback(label: string, operation: () => Promise<void>) {
  // Opening a link or Finder switches apps right away, so only report failures.
  const feedback = actionFeedback.start(label, { quiet: true });
  const request = operation();
  // Attach a rejection handler even for fire-and-forget links. Return the
  // original promise so callers that await it still receive the real error.
  void request.then(
    () => {
      actionFeedback.finish(feedback, null);
    },
    (error: unknown) => {
      actionFeedback.finish(feedback, error);
    },
  );
  return request;
}

export const backend: Backend = {
  ...driver,
  openUrl: (url) => openWithFeedback("Open link", () => driver.openUrl(url)),
  revealPath: (path) => openWithFeedback("Open in Finder", () => driver.revealPath(path)),
};

export { apiErrorOf } from "./backend";
