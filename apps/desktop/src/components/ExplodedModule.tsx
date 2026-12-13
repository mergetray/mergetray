import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

import type { ExplodedModuleHandle } from "../lib/explodedModule/scene";
import type { ModuleThemeKey } from "../lib/explodedModule/themes";

/**
 * The line-drawn module that turns above an empty tab. Click it to pull it
 * apart; hover a part to name it. Decorative: it says nothing the copy below
 * it doesn't. Where it can't be drawn (no WebGL), its label and `children`
 * show as plain text instead. `children` sit over it, positioned with the
 * --exploded-* variables the scene keeps up to date.
 */
export function ExplodedModule({
  variant,
  label = null,
  fill = false,
  children,
}: {
  variant: ModuleThemeKey;
  /** Engraved on the module's top cover. */
  label?: string | null;
  /** Fills its container with the drawing centered, and lets the wheel and pinch zoom it. Only where the container doesn't scroll. */
  fill?: boolean;
  children?: ReactNode;
}) {
  const host = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState(false);
  // A layout effect, so its cleanup runs while the module is still on the page and can fade out in place.
  useLayoutEffect(() => {
    const el = host.current;
    if (!el) return;
    let handle: ExplodedModuleHandle | null = null;
    let cancelled = false;
    void import("../lib/explodedModule/scene")
      .then(({ mountExplodedModule }) => {
        if (cancelled) return;
        handle = mountExplodedModule(el, variant, { label, fill });
      })
      .catch(() => {
        // No WebGL (or the chunk failed to load): show the label as text.
        if (!cancelled) setFailed(true);
      });
    return () => {
      cancelled = true;
      handle?.leave();
      handle?.dispose();
    };
  }, [variant, label, fill]);
  if (failed)
    return (
      <div className={fill ? "exploded-fallback exploded-fallback-fill" : "exploded-fallback"}>
        {/* Callers name the state for screen readers already. */}
        {label !== null && <strong aria-hidden="true">{label}</strong>}
        {children}
      </div>
    );
  return (
    <div ref={host} className={fill ? "exploded-module exploded-module-fill" : "exploded-module"}>
      {children && <div className="exploded-overlay">{children}</div>}
    </div>
  );
}
