import {
  ControlButton,
  Controls,
  useNodesStore,
  useOptionsStore,
  useReactFlow,
  useShallow,
  useViewportStore,
  type Rect,
} from "@xyflow/react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

import { FitWorkflowIcon } from "../Icons";

import { cardInsets, fitOpenViewport, fitViewport, leftInset } from "../../lib/workflow/fit";
import { windowOf } from "../../lib/realms";

/** Small enough for a long workflow in a short window. */
export const MIN_ZOOM = 0.1;
const ZOOMS = { min: MIN_ZOOM, max: 1.25 };

/**
 * Fits the whole workflow in the space its cards leave. `left` is only for a
 * canvas with a card on each side.
 */
function useClearFit(card: HTMLElement | null, left: HTMLElement | null = null) {
  const { setViewport, viewportInitialized } = useReactFlow();
  const canvas = useOptionsStore((store) => store.domNode);
  const width = useViewportStore((store) => store.width);
  const height = useViewportStore((store) => store.height);
  // The steps' own sizes, which can change once they're measured.
  const bounds = useNodesStore(
    useShallow((store): Rect => {
      let [x1, y1, x2, y2] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const node of store.nodeLookup.values()) {
        const { x, y } = node.internals.positionAbsolute;
        x1 = Math.min(x1, x);
        y1 = Math.min(y1, y);
        x2 = Math.max(x2, x + (node.measured.width ?? node.width ?? 0));
        y2 = Math.max(y2, y + (node.measured.height ?? node.height ?? 0));
      }
      return { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
    }),
  );
  /** Every step has its real size. */
  const measured = useNodesStore(
    (store) =>
      store.nodeLookup.size > 0 &&
      [...store.nodeLookup.values()].every((node) => (node.measured.height ?? 0) > 0),
  );
  const [insets, setInsets] = useState({ left: 0, right: 0, bottom: 0 });

  useLayoutEffect(() => {
    if (canvas === null) return;
    const measure = () => {
      const rect = canvas.getBoundingClientRect();
      const { right, bottom } = cardInsets(rect, card?.getBoundingClientRect() ?? null);
      const next = {
        left: leftInset(rect, left?.getBoundingClientRect() ?? null, right),
        right,
        bottom,
      };
      setInsets((current) =>
        current.left === next.left && current.right === next.right && current.bottom === next.bottom
          ? current
          : next,
      );
    };
    measure();
    const observer = new (windowOf(canvas).ResizeObserver)(measure);
    for (const element of [canvas, card, left]) if (element !== null) observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [canvas, card, left]);

  const fit = useCallback(
    (duration: number) => {
      if (!viewportInitialized || width === 0 || height === 0 || !Number.isFinite(bounds.width))
        return;
      void setViewport(fitViewport(bounds, { width, height }, insets, ZOOMS), { duration });
    },
    [bounds, height, insets, setViewport, viewportInitialized, width],
  );
  const fitOpen = useCallback(
    (duration: number) => {
      if (!viewportInitialized || width === 0 || height === 0 || !Number.isFinite(bounds.width))
        return;
      void setViewport(fitOpenViewport(bounds, { width, height }, insets, ZOOMS), { duration });
    },
    [bounds, height, insets, setViewport, viewportInitialized, width],
  );
  return {
    fit,
    fitOpen,
    ready: viewportInitialized && measured && width > 0 && height > 0,
    width,
    height,
  };
}

/** Zoom buttons, and one that fits the whole workflow clear of its cards. */
function FitControls({ fit }: { fit: (duration: number) => void }) {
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

/**
 * Opens a workflow being edited with readable framing between its cards.
 * Only a resize or Tidy up fits it again: adding or moving a step doesn't.
 */
export function FitOnOpen({
  card,
  left,
  tidyVersion,
}: {
  card: HTMLElement | null;
  left: HTMLElement | null;
  tidyVersion: number;
}) {
  const { fit, fitOpen, ready, width, height } = useClearFit(card, left);
  const latest = useRef(fitOpen);
  useEffect(() => {
    latest.current = fitOpen;
  }, [fitOpen]);
  useEffect(() => {
    if (!ready) return;
    // After the canvas has the steps' new places and the cards' sizes.
    const frame = requestAnimationFrame(() => {
      latest.current(0);
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [ready, width, height, tidyVersion, card, left]);
  return <FitControls fit={fit} />;
}
