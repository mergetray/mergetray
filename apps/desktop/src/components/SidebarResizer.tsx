import { useEffect, useRef, useState } from "react";

import {
  DEFAULT_SIDEBAR_WIDTH,
  MAX_SIDEBAR_WIDTH,
  MIN_SIDEBAR_WIDTH,
  clampSidebarWidth,
} from "../lib/sidebarWidth";

const KEY_STEP = 16;
const MIN_CONTENT_WIDTH = 320;

interface SidebarResizerProps {
  /** Null while the column has no width of its own: it's measured as drawn. */
  width: number | null;
  /**
   * The column that gives up space as this one grows, so it never shrinks
   * below a readable width. A column on the left of its neighbor passes "next".
   */
  shares?: "previous" | "next";
  /** The column's edge the handle is on: its left for a column at the window's right. */
  edge?: "left" | "right";
  /** The range of widths, for a column that isn't sized like the sidebar. */
  limits?: { min: number; max: number };
  /** What a double-click resets to. */
  defaultWidth?: number;
  /** Replaces resetting to `defaultWidth` on a double-click, for a width with no fixed default. */
  onReset?: () => void;
  /** Names what's resized, for assistive technology. */
  label?: string;
  /** Called as the width changes; `done` is true once the drag or key press ends. */
  onWidth: (width: number, done: boolean) => void;
}

/** Drag, use the arrow keys, or double-click to reset a sidebar width. */
export function SidebarResizer({
  width,
  shares,
  edge = "right",
  limits,
  defaultWidth = DEFAULT_SIDEBAR_WIDTH,
  onReset,
  label = "Resize sidebar",
  onWidth,
}: SidebarResizerProps) {
  const drag = useRef<{ startX: number; startWidth: number; width: number } | null>(null);

  const resizer = useRef<HTMLDivElement>(null);
  const [maxWidth, setMaxWidth] = useState(MAX_SIDEBAR_WIDTH);
  useEffect(() => {
    if (shares === undefined) return;
    const sidebar = resizer.current?.parentElement;
    const content =
      shares === "previous" ? sidebar?.previousElementSibling : sidebar?.nextElementSibling;
    if (!sidebar || !content) return;
    const observer = new ResizeObserver(() => {
      setMaxWidth(
        Math.max(
          MIN_SIDEBAR_WIDTH,
          sidebar.getBoundingClientRect().width +
            content.getBoundingClientRect().width -
            MIN_CONTENT_WIDTH,
        ),
      );
    });
    observer.observe(sidebar);
    observer.observe(content);
    return () => {
      observer.disconnect();
    };
  }, [shares]);

  const clampWidth = (next: number) =>
    limits
      ? Math.round(Math.max(limits.min, Math.min(limits.max, next)))
      : clampSidebarWidth(next, maxWidth);
  /** Moving the left edge left makes the column wider. */
  const grows = edge === "left" ? -1 : 1;

  const drawn = () =>
    width ?? Math.round(resizer.current?.parentElement?.getBoundingClientRect().width ?? 0);

  // A column with no width of its own still reports where it is, as drawn.
  const [drawnWidth, setDrawnWidth] = useState<number | null>(null);
  const measured = width === null;
  useEffect(() => {
    const column = resizer.current?.parentElement;
    if (!measured || !column) return;
    const observer = new ResizeObserver(() => {
      setDrawnWidth(Math.round(column.getBoundingClientRect().width));
    });
    observer.observe(column);
    return () => {
      observer.disconnect();
    };
  }, [measured]);

  const end = (event: React.PointerEvent<HTMLDivElement>) => {
    const current = drag.current;
    if (current === null) return;
    drag.current = null;
    event.currentTarget.releasePointerCapture(event.pointerId);
    delete document.documentElement.dataset["resizing"];
    onWidth(current.width, true);
  };

  return (
    <div
      ref={resizer}
      className="sidebar-resizer"
      data-edge={edge}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={width ?? drawnWidth ?? undefined}
      aria-valuemin={limits?.min ?? MIN_SIDEBAR_WIDTH}
      aria-valuemax={limits?.max ?? maxWidth}
      tabIndex={0}
      title={
        onReset
          ? "Drag to resize, double-click to reset to half"
          : "Drag to resize, double-click to reset"
      }
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        const startWidth = drawn();
        drag.current = { startX: event.clientX, startWidth, width: startWidth };
        document.documentElement.dataset["resizing"] = "";
      }}
      onPointerMove={(event) => {
        const current = drag.current;
        if (current === null) return;
        current.width = clampWidth(current.startWidth + grows * (event.clientX - current.startX));
        onWidth(current.width, false);
      }}
      onPointerUp={end}
      onPointerCancel={end}
      onDoubleClick={() => {
        if (onReset) onReset();
        else onWidth(defaultWidth, true);
      }}
      onKeyDown={(event) => {
        const step =
          event.key === "ArrowLeft" ? -KEY_STEP : event.key === "ArrowRight" ? KEY_STEP : 0;
        if (step === 0) return;
        event.preventDefault();
        onWidth(clampWidth(drawn() + grows * step), true);
      }}
    />
  );
}
