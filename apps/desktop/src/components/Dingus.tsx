import { useEffect, useRef, useState } from "react";

import type { DingusHandle, DingusMood } from "../lib/dingus/scene";
import { OracleIcon } from "./Icons";

/**
 * Dingus in 3D. He spins once when pointed at, and moves and glows to suit his `mood`.
 * His picture stands in until he loads, and wherever he can't be drawn (no WebGL).
 */
export function Dingus({ size, mood }: { size: number; mood: DingusMood }) {
  const host = useRef<HTMLSpanElement>(null);
  const [handle, setHandle] = useState<DingusHandle | null>(null);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    let mounted: DingusHandle | null = null;
    let cancelled = false;
    const gone = () => cancelled;
    const remove = () => {
      mounted?.dispose();
      mounted = null;
    };
    void import("../lib/dingus/scene")
      .then(async ({ mountDingus }) => {
        if (gone()) return;
        const ready = await mountDingus(el, size, () => {
          remove();
          setHandle(null);
        });
        // Taken off the page while he was getting ready.
        if (gone()) {
          ready.dispose();
          return;
        }
        mounted = ready;
        setHandle(ready);
      })
      .catch(() => {
        // No WebGL (or the chunk failed to load): his picture stays.
      });
    return () => {
      cancelled = true;
      remove();
      setHandle(null);
    };
  }, [size]);

  useEffect(() => {
    handle?.setMood(mood);
  }, [handle, mood]);

  return (
    <span
      ref={host}
      className="dingus"
      style={{ width: size, height: size }}
      onPointerEnter={() => handle?.whirl()}
    >
      {handle === null && <OracleIcon size={size} />}
    </span>
  );
}
