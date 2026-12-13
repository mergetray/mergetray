import {
  ControlButton,
  Controls,
  useNodesInitialized,
  useNodesStore,
  useReactFlow,
  useShallow,
  useViewportStore,
  type Rect,
} from "@xyflow/react";
import { useCallback, useLayoutEffect, useRef } from "react";

import { FitWorkflowIcon } from "../Icons";

import { fitViewport } from "../../lib/workflow/fit";

/** Small enough for a long workflow in a short window. */
export const MIN_ZOOM = 0.1;
const ZOOMS = { min: MIN_ZOOM, max: 1.25 };
const NO_INSETS = { right: 0, bottom: 0 };

/**
 * Keeps the whole workflow framed inside the unobstructed canvas. Once someone
 * moves or zooms it, only a canvas resize or the fit button fits it again.
 */
export function FitWorkflowCanvas() {
  const { setViewport, viewportInitialized } = useReactFlow();
  const nodesInitialized = useNodesInitialized();
  const width = useViewportStore((store) => store.width);
  const height = useViewportStore((store) => store.height);
  // The steps' own sizes, which can change once they're measured.
  const bounds = useNodesStore(
    useShallow((store): Rect => {
      let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const node of store.nodeLookup.values()) {
        const { x, y } = node.internals.positionAbsolute;
        left = Math.min(left, x);
        top = Math.min(top, y);
        right = Math.max(right, x + (node.measured.width ?? node.width ?? 0));
        bottom = Math.max(bottom, y + (node.measured.height ?? node.height ?? 0));
      }
      return { x: left, y: top, width: right - left, height: bottom - top };
    }),
  );

  const fit = useCallback(
    (duration: number) => {
      if (!viewportInitialized || !nodesInitialized || width === 0 || height === 0) return false;
      void setViewport(fitViewport(bounds, { width, height }, NO_INSETS, ZOOMS), { duration });
      return true;
    },
    [bounds, height, nodesInitialized, setViewport, viewportInitialized, width],
  );
  // Fit measured nodes before the first paint, without animating.
  const shown = useRef(false);
  useLayoutEffect(() => {
    if (fit(shown.current ? 150 : 0)) shown.current = true;
  }, [fit]);

  return (
    <Controls showInteractive={false} showFitView={false}>
      <ControlButton
        title="Fit workflow"
        aria-label="Fit workflow"
        onClick={() => {
          fit(200);
        }}
      >
        <FitWorkflowIcon />
      </ControlButton>
    </Controls>
  );
}
