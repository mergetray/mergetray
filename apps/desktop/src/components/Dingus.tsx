import { type PointerEvent, useEffect, useRef, useState } from "react";

import type { DingusHandle, DingusMood } from "../lib/dingus/scene";
import { OracleIcon } from "./Icons";

/**
 * Dingus in 3D. He spins twice, a random way round, when pointed at, bounces each
 * time `clicks` goes up (on top of any spin), and moves and glows to suit his `mood`.
 * Raising `spins` spins him once round without being pointed at.
 * His picture stands in until he loads, and wherever he can't be drawn (no WebGL).
 */
export function Dingus({
  size,
  mood,
  clicks = 0,
  spins = 0,
}: {
  size: number;
  mood: DingusMood;
  clicks?: number;
  spins?: number;
}) {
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

  /**
   * Whether the pointer is over him. Pressing the button around him captures the
   * pointer, which reads as leaving and coming back on release, so a leave only
   * counts once the pointer is really off him: a click shouldn't spin him again.
   */
  const pointedAt = useRef(false);
  const onPointerEnter = () => {
    if (pointedAt.current) return;
    pointedAt.current = true;
    handle?.whirl(2);
  };
  const onPointerLeave = (event: PointerEvent<HTMLSpanElement>) => {
    const { left, right, top, bottom } = event.currentTarget.getBoundingClientRect();
    const { clientX: x, clientY: y } = event;
    if (x > left && x < right && y > top && y < bottom) return;
    pointedAt.current = false;
  };

  const seenClicks = useRef(clicks);
  useEffect(() => {
    if (clicks === seenClicks.current) return;
    seenClicks.current = clicks;
    handle?.bounce();
  }, [handle, clicks]);

  const seenSpins = useRef(spins);
  useEffect(() => {
    if (spins === seenSpins.current) return;
    seenSpins.current = spins;
    handle?.whirl(1);
  }, [handle, spins]);

  return (
    <span
      ref={host}
      className="dingus"
      style={{ width: size, height: size }}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
    >
      {handle === null && <OracleIcon size={size} />}
    </span>
  );
}
