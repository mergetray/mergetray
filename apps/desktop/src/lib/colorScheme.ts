import { useSyncExternalStore } from "react";

import type { ColorScheme } from "./githubMarkdown";

/** The app's color scheme, as `App` sets it on `<html data-theme>`. */
export function currentColorScheme(): ColorScheme {
  return document.documentElement.dataset["theme"] === "dark" ? "dark" : "light";
}

function subscribe(onChange: () => void): () => void {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  return () => {
    observer.disconnect();
  };
}

/** The app's color scheme, updating when the theme changes. */
export function useColorScheme(): ColorScheme {
  return useSyncExternalStore(subscribe, currentColorScheme);
}
