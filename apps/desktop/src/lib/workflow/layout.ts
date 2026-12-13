/**
 * Automatic layout for the workflow canvas. The definition holds no positions;
 * the canvas asks for them here whenever the graph changes, so the drawing
 * can never say something the definition does not.
 */
import dagre from "@dagrejs/dagre";

import { outputPorts, type NodeBody, type NodeId, type WorkflowDefinition } from "./model";

export interface Position {
  x: number;
  y: number;
}

interface Size {
  width: number;
  height: number;
}

const NODE_WIDTH = 260;

/** A guess at each step's rendered height, enough for dagre to space ranks. */
function nodeSize(body: NodeBody): Size {
  const ports = outputPorts(body).length;
  const base = body.kind === "trigger" ? 76 : body.kind === "end" ? 64 : 84;
  return { width: NODE_WIDTH, height: base + (ports > 1 ? 22 : 0) };
}

/** Dagre writes the centre of each node onto the label it was given. */
interface Placed extends Size {
  x?: number;
  y?: number;
}

interface GraphOptions {
  rankdir: string;
  nodesep: number;
  ranksep: number;
  marginx: number;
  marginy: number;
}

export function layout(
  definition: WorkflowDefinition,
  size: (body: NodeBody) => Size = nodeSize,
): Map<NodeId, Position> {
  // Steps are placed by their tops, so any extra height is space underneath.
  const sizeOf = (body: NodeBody) => {
    const { width, height } = size(body);
    return { width, height: height + (outputPorts(body).length > 2 ? 40 : 0) };
  };
  const graph = new dagre.graphlib.Graph<GraphOptions, Placed, Record<string, never>>();
  graph.setGraph({
    rankdir: "TB",
    nodesep: NODE_GAP,
    ranksep: 72,
    marginx: 24,
    marginy: 24,
  });
  graph.setDefaultEdgeLabel(() => ({}));
  for (const node of definition.nodes) graph.setNode(node.id, { ...sizeOf(node.body) });
  // Dagre orders a rank partly by edge insertion order, so feed edges in port order
  // and the targets tend to land left to right under their ports.
  const portIndex = new Map(
    definition.nodes.map((node) => [
      node.id,
      new Map(outputPorts(node.body).map((port, index) => [port.id, index])),
    ]),
  );
  const ordered = [...definition.edges].sort(
    (a, b) => (portIndex.get(a.from)?.get(a.port) ?? 0) - (portIndex.get(b.from)?.get(b.port) ?? 0),
  );
  for (const edge of ordered) graph.setEdge(edge.from, edge.to);
  dagre.layout(graph);
  const centres = new Map<NodeId, Position>();
  for (const node of definition.nodes) {
    const placed: Placed = graph.node(node.id);
    centres.set(node.id, { x: placed.x ?? 0, y: placed.y ?? 0 });
  }
  const widths = new Map(definition.nodes.map((node) => [node.id, sizeOf(node.body).width]));
  alignUnderPorts(definition, centres, portIndex, (id) => widths.get(id) ?? NODE_WIDTH);
  const positions = new Map<NodeId, Position>();
  for (const node of definition.nodes) {
    const centre = centres.get(node.id) ?? { x: 0, y: 0 };
    const { width, height } = sizeOf(node.body);
    positions.set(node.id, { x: centre.x - width / 2, y: centre.y - height / 2 });
  }
  return positions;
}

const NODE_GAP = 64;

/**
 * Dagre doesn't know which port an edge leaves from, so a step reached from a
 * right-hand port (Failed, Otherwise) can land on the left. Row by row, top
 * down, this orders each row by where its incoming handles sit, then places
 * it: a step on the main path (reached through its parent's first port) stays
 * under its parent, and the rest move aside to make room on their own side.
 */
function alignUnderPorts(
  definition: WorkflowDefinition,
  centres: Map<NodeId, Position>,
  portIndex: Map<NodeId, Map<string, number>>,
  widthOf: (id: NodeId) => number,
): void {
  const portCount = new Map(definition.nodes.map((n) => [n.id, outputPorts(n.body).length]));
  const rows = new Map<number, NodeId[]>();
  for (const [id, centre] of centres) {
    const y = Math.round(centre.y);
    rows.set(y, [...(rows.get(y) ?? []), id]);
  }
  for (const y of [...rows.keys()].sort((a, b) => a - b)) {
    const placed = (rows.get(y) ?? []).flatMap((id) => {
      // Only edges from rows above: a loop back up doesn't pull a step around.
      const incoming = definition.edges.flatMap((edge) => {
        const parent = centres.get(edge.from);
        if (edge.to !== id || parent === undefined || parent.y >= y) return [];
        const ports = portCount.get(edge.from) ?? 1;
        const index = portIndex.get(edge.from)?.get(edge.port) ?? 0;
        const handle = parent.x + ((index + 0.5) / ports - 0.5) * widthOf(edge.from);
        return [{ parent: parent.x, handle, main: index === 0 }];
      });
      if (incoming.length === 0) return [];
      const mean = (values: number[]) => values.reduce((a, b) => a + b, 0) / values.length;
      return [
        {
          id,
          key: mean(incoming.map((edge) => edge.handle)),
          target: mean(incoming.map((edge) => edge.parent)),
          main: incoming.some((edge) => edge.main),
        },
      ];
    });
    if (placed.length === 0) continue;
    placed.sort((a, b) => a.key - b.key);
    // Left to right, each at its target or just clear of the one before.
    const xs: number[] = [];
    for (const [i, step] of placed.entries()) {
      const before = placed[i - 1];
      const clear =
        before === undefined ? 0 : (widthOf(before.id) + widthOf(step.id)) / 2 + NODE_GAP;
      xs.push(Math.max(step.target, (xs[i - 1] ?? -Infinity) + clear));
    }
    // Then shift the row so the main path sits under its parents.
    const anchors = placed.some((step) => step.main) ? placed.filter((s) => s.main) : placed;
    const drift =
      anchors.reduce((sum, step) => sum + (xs[placed.indexOf(step)] ?? 0) - step.target, 0) /
      anchors.length;
    for (const [i, step] of placed.entries()) {
      const centre = centres.get(step.id);
      if (centre !== undefined) centre.x = (xs[i] ?? centre.x) - drift;
    }
  }
}
