import { useEffect, useEffectEvent } from "react";
import { listenForGlobalKeydown } from "./globalKeydown";

export function useGlobalKeydown(
  handler: (event: KeyboardEvent) => void,
  {
    capture = false,
    enabled = true,
    target = "window",
  }: {
    capture?: boolean;
    enabled?: boolean;
    target?: "window" | "document";
  } = {},
): void {
  const onKeydown = useEffectEvent(handler);
  useEffect(() => {
    if (!enabled) return;
    return listenForGlobalKeydown(
      target === "window" ? window : document,
      (event) => {
        onKeydown(event);
      },
      capture,
    );
  }, [capture, enabled, target]);
}
