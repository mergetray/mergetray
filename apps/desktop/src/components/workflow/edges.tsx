import { BaseEdge, getSimpleBezierPath, useInternalNode, type EdgeProps } from "@xyflow/react";

import { LOOP_DROP, LOOP_OUT } from "../../lib/workflow/fit";

const CORNER = 12;
/** Two loops through the same gap, one each way, run this far apart. */
const LANE = 8;
/** The arrowhead's half width and length. */
const ARROW_HALF = 5;
const ARROW_LENGTH = 9;

/** A path through `points` with each corner rounded. */
function rounded(points: { x: number; y: number }[]): string {
  const [first, ...rest] = points;
  if (first === undefined) return "";
  let path = `M ${String(first.x)} ${String(first.y)}`;
  rest.forEach((point, index) => {
    const previous = points[index] ?? point;
    const next = rest[index + 1];
    if (next === undefined) {
      path += ` L ${String(point.x)} ${String(point.y)}`;
      return;
    }
    // Stop short of the corner, then curve round it.
    const inLength = Math.hypot(point.x - previous.x, point.y - previous.y);
    const outLength = Math.hypot(next.x - point.x, next.y - point.y);
    const r = Math.min(CORNER, inLength / 2, outLength / 2);
    const before = {
      x: point.x - ((point.x - previous.x) / (inLength || 1)) * r,
      y: point.y - ((point.y - previous.y) / (inLength || 1)) * r,
    };
    const after = {
      x: point.x + ((next.x - point.x) / (outLength || 1)) * r,
      y: point.y + ((next.y - point.y) / (outLength || 1)) * r,
    };
    path += ` L ${String(before.x)} ${String(before.y)} Q ${String(point.x)} ${String(point.y)} ${String(after.x)} ${String(after.y)}`;
  });
  return path;
}

/**
 * Every workflow edge. Forward, it's a smooth S-curve from the port down to
 * the next step. When the target isn't below (a loop back up, or a step
 * beside it), a curve would cut through the steps, so instead it leaves
 * downward, runs up through the gap between the two steps, and comes in from
 * above. Only steps that overlap side to side send it round the outside.
 */
function FlowEdge(props: EdgeProps) {
  const { source, target, sourceX, sourceY, targetX, targetY, label, style } = props;
  const from = useInternalNode(source);
  const to = useInternalNode(target);
  const loops = targetY < sourceY + LOOP_DROP;
  if (!loops || from === undefined || to === undefined) {
    const [path, labelX, labelY] = getSimpleBezierPath(props);
    return (
      <Drawn path={path} labelX={labelX} labelY={labelY} {...{ label, style, targetX, targetY }} />
    );
  }
  const box = (node: typeof from) => {
    const { x, y } = node.internals.positionAbsolute;
    return { left: x, right: x + (node.measured.width ?? 0), top: y };
  };
  const a = box(from);
  const b = box(to);
  let outside: number;
  if (b.left > a.right) {
    // Target to the right: up the gap, just left of its middle.
    outside = (a.right + b.left) / 2 - LANE;
  } else if (b.right < a.left) {
    // Target to the left: up the gap, just right of its middle.
    outside = (b.right + a.left) / 2 + LANE;
  } else {
    // They overlap: round whichever outside edge is nearer the source's port.
    const rightEdge = Math.max(a.right, b.right);
    const leftEdge = Math.min(a.left, b.left);
    outside =
      rightEdge - sourceX <= sourceX - leftEdge ? rightEdge + LOOP_OUT : leftEdge - LOOP_OUT;
  }
  const below = sourceY + LOOP_DROP;
  const above = Math.min(targetY, b.top) - LOOP_DROP;
  const path = rounded([
    { x: sourceX, y: sourceY },
    { x: sourceX, y: below },
    { x: outside, y: below },
    { x: outside, y: above },
    { x: targetX, y: above },
    { x: targetX, y: targetY },
  ]);
  return (
    <Drawn
      path={path}
      // By the port it leaves, where it says which way out it is.
      labelX={(sourceX + outside) / 2}
      labelY={below}
      {...{ label, style, targetX, targetY }}
    />
  );
}

/**
 * The edge's line and its arrowhead. The arrowhead is drawn here, in the
 * line's own color, rather than as an SVG marker: WebKit doesn't repaint a
 * line whose marker is swapped, so a lit edge kept a dim arrowhead.
 */
function Drawn({
  path,
  labelX,
  labelY,
  label,
  style,
  targetX,
  targetY,
}: {
  path: string;
  labelX: number;
  labelY: number;
  label: EdgeProps["label"];
  style: EdgeProps["style"];
  targetX: number;
  targetY: number;
}) {
  // Every edge comes into its step from above, so the arrowhead points down.
  const arrow = `M ${String(targetX - ARROW_HALF)} ${String(targetY - ARROW_LENGTH)} L ${String(targetX + ARROW_HALF)} ${String(targetY - ARROW_LENGTH)} L ${String(targetX)} ${String(targetY)} Z`;
  return (
    <>
      <BaseEdge
        path={path}
        labelX={labelX}
        labelY={labelY}
        label={label}
        {...(style === undefined ? {} : { style })}
      />
      <path
        d={arrow}
        className="workflow-arrow"
        style={{ fill: style?.stroke, stroke: style?.stroke }}
      />
    </>
  );
}

export const edgeTypes = { flow: FlowEdge };
