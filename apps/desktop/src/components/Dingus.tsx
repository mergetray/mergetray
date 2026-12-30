import { type PointerEvent, useEffect, useEffectEvent, useRef, useState } from "react";

import {
  SKIN_BLEED,
  type CustomSkin,
  type DingusHandle,
  type DingusMood,
} from "../lib/dingus/skin";
import { OracleIcon } from "./Icons";

/**
 * Dingus in 3D. He spins twice, a random way round, when pointed at, bounces each
 * time `clicks` goes up (on top of any spin), and moves and glows to suit his `mood`.
 * Raising `spins` spins him once round without being pointed at.
 * He's drawn by a skin in a worker (lib/dingus/host.ts): the wizard, or a custom
 * `skin`. His picture stands in until he loads, and wherever he can't be drawn.
 *
 * A custom skin that fails is swapped for the wizard, and `onSkinFailed` says why.
 * With `fallback` off (the skin maker's preview), its picture stays instead.
 */
export function Dingus({
  size,
  mood,
  clicks = 0,
  spins = 0,
  skin = null,
  fallback = true,
  onSkinFailed,
}: {
  size: number;
  mood: DingusMood;
  clicks?: number;
  spins?: number;
  skin?: CustomSkin | null;
  fallback?: boolean;
  onSkinFailed?: (detail: string) => void;
}) {
  const host = useRef<HTMLSpanElement>(null);
  const [handle, setHandle] = useState<DingusHandle | null>(null);
  /** The custom skin that failed here, so it isn't tried again. */
  const [failedSource, setFailedSource] = useState<string | null>(null);
  const failed = skin?.source === failedSource;
  /** What to draw: a custom skin's module, the wizard (null), or nothing while its picture stays. */
  const source = skin !== null && !failed ? skin.source : failed && !fallback ? undefined : null;
  const reportFailure = useEffectEvent((detail: string) => {
    onSkinFailed?.(detail);
  });

  useEffect(() => {
    const el = host.current;
    if (!el || source === undefined) return;
    const fail = (detail: string) => {
      if (source === null) return;
      reportFailure(detail);
      setFailedSource(source);
    };
    let mounted: DingusHandle | null = null;
    let cancelled = false;
    const gone = () => cancelled;
    const remove = () => {
      mounted?.dispose();
      mounted = null;
    };
    void import("../lib/dingus/host")
      .then(async ({ mountDingus }) => {
        if (gone()) return;
        const ready = await mountDingus(
          el,
          size,
          (detail) => {
            remove();
            setHandle(null);
            fail(detail);
          },
          source,
        );
        // Taken off the page while he was getting ready.
        if (gone()) {
          ready.dispose();
          return;
        }
        mounted = ready;
        setHandle(ready);
      })
      .catch((error: unknown) => {
        // No WebGL in a worker, or the chunk didn't load: his picture stays. A
        // custom skin that failed makes way for the wizard.
        if (!gone()) fail(error instanceof Error ? error.message : String(error));
      });
    return () => {
      cancelled = true;
      remove();
      setHandle(null);
    };
  }, [size, source]);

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
      {handle === null &&
        (skin !== null && (!failed || !fallback) ? (
          <img
            className="dingus-picture"
            src={skin.picture}
            alt=""
            width={size * SKIN_BLEED}
            height={size * SKIN_BLEED}
          />
        ) : (
          <OracleIcon size={size} />
        ))}
    </span>
  );
}
