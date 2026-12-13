import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";

import type { ReadinessCategory } from "../../bindings/ReadinessCategory";
import {
  clampDockSize,
  cycleDockPreference,
  dockAxis,
  maxDockSize,
  minDockSize,
  nextDockPlacement,
  readDockCollapsed,
  readDockPreference,
  readDockSize,
  resolveDockPlacement,
  shownDockSize,
  writeDockCollapsed,
  writeDockPreference,
  writeDockSize,
  type DockAxis,
  type DockPlacement,
  type DockPreference,
} from "../../lib/workflow/dock";
import { Button } from "../Button";
import { IconButton } from "../IconButton";
import { CloseIcon, PanelBottomIcon, PanelLeftIcon, PanelRightIcon, PanelTopIcon } from "../Icons";

interface StreamWorkflowDockProps {
  status: ReadinessCategory;
  /** Workflow title shown in the dock header bar and collapsed chip. */
  title?: string;
  /** Increment when a graph node is selected so a collapsed dock opens to show it. */
  expandRequest?: number;
  canvas: ReactNode;
  details: ReactNode;
}

const PLACEMENT_ICON: Record<DockPlacement, typeof PanelTopIcon> = {
  top: PanelTopIcon,
  right: PanelRightIcon,
  bottom: PanelBottomIcon,
  left: PanelLeftIcon,
};

const PLACEMENT_LABEL: Record<DockPlacement, string> = {
  top: "Dock at top",
  right: "Dock on right",
  bottom: "Dock at bottom",
  left: "Dock on left",
};

/**
 * Non-overlapping split dock for the stream Workflow tab. Docks workflow
 * details on the right when wide and above the canvas when narrower. Its
 * button cycles top, right, bottom, and left; its inner edge resizes it; and
 * it collapses to a small reopen chip.
 */
export function StreamWorkflowDock({
  status,
  title = "Workflow details",
  expandRequest = 0,
  canvas,
  details,
}: StreamWorkflowDockProps) {
  const layoutRef = useRef<HTMLDivElement>(null);
  const [pane, setPane] = useState<Record<DockAxis, number>>({ width: 0, height: 0 });
  const paneWidth = pane.width;
  const [preference, setPreference] = useState<DockPreference>(readDockPreference);
  const [sizes, setSizes] = useState<Record<DockAxis, number | null>>(() => ({
    width: readDockSize("width"),
    height: readDockSize("height"),
  }));
  const [collapsedState, setCollapsedState] = useState(() => ({
    collapsed: readDockCollapsed(),
    request: expandRequest,
  }));

  const collapsed = collapsedState.collapsed && collapsedState.request === expandRequest;
  const placement = resolveDockPlacement(preference, paneWidth);
  const axis = dockAxis(placement);
  const paneSize = pane[axis];
  // Fitted to the pane as shown, so a size saved in a larger pane leaves the
  // canvas room when the window or pane shrinks.
  const size = shownDockSize(sizes[axis], axis, paneSize);
  const next = nextDockPlacement(placement);
  const NextIcon = PLACEMENT_ICON[next];
  const PlacementIcon = PLACEMENT_ICON[placement];

  useLayoutEffect(() => {
    const element = layoutRef.current;
    if (element === null) return;
    const measure = () => {
      const rect = element.getBoundingClientRect();
      const width = Math.round(rect.width);
      const height = Math.round(rect.height);
      setPane((current) =>
        current.width === width && current.height === height ? current : { width, height },
      );
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  useEffect(() => {
    writeDockCollapsed(collapsed);
  }, [collapsed]);

  const cyclePlacement = () => {
    setPreference((current) => {
      const cycled = cycleDockPreference(current, paneWidth);
      writeDockPreference(cycled);
      return cycled;
    });
  };

  const setCollapsed = (value: boolean) => {
    setCollapsedState({ collapsed: value, request: expandRequest });
    writeDockCollapsed(value);
  };

  const resize = (value: number | null) => {
    setSizes((current) => ({ ...current, [axis]: value }));
    writeDockSize(axis, value);
  };

  return (
    <div
      ref={layoutRef}
      className="stream-workflow-layout"
      data-status={status}
      data-dock={placement}
      data-dock-collapsed={collapsed ? "" : undefined}
    >
      <div className="stream-workflow-canvas-pane">
        {canvas}
        {collapsed && (
          <Button
            variant="outline"
            size="compact"
            className="stream-workflow-reopen"
            title="Show workflow details"
            iconRight={<PlacementIcon />}
            onClick={() => {
              setCollapsed(false);
            }}
          >
            <span className="stream-workflow-dock-dot" aria-hidden="true" />
            <span className="stream-workflow-dock-title">{title}</span>
          </Button>
        )}
      </div>
      {!collapsed && (
        <aside
          className="stream-workflow-dock"
          aria-label={title}
          data-sized={size === null ? undefined : ""}
          style={size === null ? undefined : { flexBasis: `${String(size)}px` }}
        >
          <DockResizer placement={placement} pane={paneSize} onResize={resize} />
          <DockScroll
            bar={
              <div className="stream-workflow-dock-bar">
                <span className="stream-workflow-dock-label">
                  <span className="stream-workflow-dock-dot" aria-hidden="true" />
                  <span className="stream-workflow-dock-title">{title}</span>
                </span>
                <div className="stream-workflow-dock-actions">
                  <IconButton size="compact" label={PLACEMENT_LABEL[next]} onClick={cyclePlacement}>
                    <NextIcon />
                  </IconButton>
                  <IconButton
                    size="compact"
                    label="Collapse workflow details"
                    onClick={() => {
                      setCollapsed(true);
                    }}
                  >
                    <CloseIcon />
                  </IconButton>
                </div>
              </div>
            }
          >
            {details}
          </DockScroll>
        </aside>
      )}
    </div>
  );
}

interface ScrollState {
  /** Scrolled away from the top. */
  scrolled: boolean;
  /** More to see below. */
  more: boolean;
}

/** Where `body` is scrolled, keeping `current` when nothing changed. */
function scrollState(body: HTMLElement, current: ScrollState): ScrollState {
  const scrolled = body.scrollTop > 0;
  const more = body.scrollTop + body.clientHeight < body.scrollHeight - 1;
  return current.scrolled === scrolled && current.more === more ? current : { scrolled, more };
}

/** How long the scrollbar stays after scrolling stops. */
const SCROLLBAR_IDLE_MS = 900;

/**
 * The header bar and the scrolling details. A shadow under the bar fades in
 * once the details scroll, and one inside the bottom edge shows while there's
 * more below.
 */
function DockScroll({ bar, children }: { bar: ReactNode; children: ReactNode }) {
  const bodyRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState<ScrollState>({ scrolled: false, more: false });

  const idleTimer = useRef(0);

  // Like macOS's overlay scrollbars: the thumb shows while scrolling and
  // hides a moment after it stops. Set on the element, so scrolling doesn't re-render.
  const onScroll = () => {
    const body = bodyRef.current;
    if (body === null) return;
    setScroll((current) => scrollState(body, current));
    body.dataset["scrolling"] = "";
    window.clearTimeout(idleTimer.current);
    idleTimer.current = window.setTimeout(() => {
      delete body.dataset["scrolling"];
    }, SCROLLBAR_IDLE_MS);
  };

  useEffect(
    () => () => {
      window.clearTimeout(idleTimer.current);
    },
    [],
  );

  useLayoutEffect(() => {
    const body = bodyRef.current;
    const content = contentRef.current;
    if (body === null || content === null) return;
    const update = () => {
      setScroll((current) => scrollState(body, current));
    };
    update();
    // The body resizes with the dock; the content as sections open and change.
    const observer = new ResizeObserver(update);
    observer.observe(body);
    observer.observe(content);
    return () => {
      observer.disconnect();
    };
  }, []);

  return (
    <div
      className="stream-workflow-dock-scroll"
      data-scrolled={scroll.scrolled ? "" : undefined}
      data-more={scroll.more ? "" : undefined}
    >
      {bar}
      <div ref={bodyRef} className="stream-workflow-dock-body" onScroll={onScroll}>
        <div ref={contentRef} className="stream-workflow-dock-content">
          {children}
        </div>
      </div>
    </div>
  );
}

const KEY_STEP = 16;
const KEY_STEP_LARGE = 48;

/** Which way the pointer moves to grow the dock, per placement. */
const GROW: Record<DockPlacement, { axis: "x" | "y"; sign: 1 | -1; grow: string; shrink: string }> =
  {
    left: { axis: "x", sign: 1, grow: "ArrowRight", shrink: "ArrowLeft" },
    right: { axis: "x", sign: -1, grow: "ArrowLeft", shrink: "ArrowRight" },
    top: { axis: "y", sign: 1, grow: "ArrowDown", shrink: "ArrowUp" },
    bottom: { axis: "y", sign: -1, grow: "ArrowUp", shrink: "ArrowDown" },
  };

/**
 * The dock's edge facing the canvas: drag or use the arrow keys to resize,
 * double-click to return to the default size.
 */
function DockResizer({
  placement,
  pane,
  onResize,
}: {
  placement: DockPlacement;
  /** The layout's size along the dock's axis. */
  pane: number;
  /** Null returns to the default size. */
  onResize: (size: number | null) => void;
}) {
  const axis = dockAxis(placement);
  const grow = GROW[placement];
  const handleRef = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(0);
  const current = () => {
    const rect = handleRef.current?.parentElement?.getBoundingClientRect();
    return (axis === "width" ? rect?.width : rect?.height) ?? 0;
  };

  // The dock's size as shown, for screen readers, including the default size
  // and live while dragging.
  useLayoutEffect(() => {
    const dock = handleRef.current?.parentElement;
    if (dock === null || dock === undefined) return;
    const measure = () => {
      const rect = dock.getBoundingClientRect();
      const size = Math.round(axis === "width" ? rect.width : rect.height);
      setShown((value) => (value === size ? value : size));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(dock);
    return () => {
      observer.disconnect();
    };
  }, [axis]);

  return (
    <div
      ref={handleRef}
      className="stream-workflow-dock-resize"
      role="separator"
      aria-orientation={axis === "width" ? "vertical" : "horizontal"}
      aria-label="Resize workflow details"
      aria-valuenow={shown}
      aria-valuemin={minDockSize(axis)}
      aria-valuemax={maxDockSize(axis, pane)}
      title="Drag to resize, double-click to reset"
      tabIndex={0}
      onPointerDown={(event) => {
        if (event.button !== 0) return;
        const dock = event.currentTarget.parentElement;
        if (dock === null) return;
        event.preventDefault();
        // Measured once; while dragging, the dock is sized directly, once a
        // frame, and the size is kept when the drag ends.
        const start = grow.axis === "x" ? event.clientX : event.clientY;
        const startSize = current();
        const paneSize = pane;
        let size: number | null = null;
        let frame = 0;
        const handle = event.currentTarget;
        handle.setPointerCapture(event.pointerId);
        handle.dataset["dragging"] = "";
        const move = (moved: PointerEvent) => {
          const at = grow.axis === "x" ? moved.clientX : moved.clientY;
          size = clampDockSize(startSize + grow.sign * (at - start), axis, paneSize);
          if (frame) return;
          frame = requestAnimationFrame(() => {
            frame = 0;
            if (size !== null) dock.style.flexBasis = `${String(size)}px`;
          });
        };
        const up = () => {
          handle.removeEventListener("pointermove", move);
          handle.removeEventListener("pointerup", up);
          handle.removeEventListener("pointercancel", up);
          handle.removeEventListener("lostpointercapture", up);
          cancelAnimationFrame(frame);
          delete handle.dataset["dragging"];
          if (size === null) return;
          dock.style.flexBasis = `${String(size)}px`;
          onResize(size);
        };
        handle.addEventListener("pointermove", move);
        handle.addEventListener("pointerup", up);
        handle.addEventListener("pointercancel", up);
        handle.addEventListener("lostpointercapture", up);
      }}
      onDoubleClick={() => {
        onResize(null);
      }}
      onKeyDown={(event) => {
        const step = event.shiftKey ? KEY_STEP_LARGE : KEY_STEP;
        const delta = event.key === grow.grow ? step : event.key === grow.shrink ? -step : 0;
        if (delta === 0) return;
        event.preventDefault();
        onResize(clampDockSize(current() + delta, axis, pane));
      }}
    />
  );
}
