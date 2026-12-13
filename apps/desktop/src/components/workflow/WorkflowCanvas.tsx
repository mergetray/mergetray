import {
  Background,
  ConnectionLineType,
  Panel,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type Connection,
  type Edge,
  type EdgeChangeset,
  type IsValidConnection,
  type NodeChangeset,
} from "@xyflow/react";
import { useCallback, useMemo, useState, type ReactNode } from "react";

import "@xyflow/react/dist/style.css";

import { layout, type Position } from "../../lib/workflow/layout";
import {
  NODE_KIND_LABEL,
  addNode,
  addableKinds,
  connect,
  newNode,
  outputPorts,
  type NodeId,
  type Problem,
  type WorkflowDefinition,
} from "../../lib/workflow/model";
import { loopLimit, removeParts } from "../../lib/workflow/placement";
import { fillShared } from "../../lib/workflow/shared";
import { Modal } from "../Modal";
import { edgeTypes } from "./edges";
import type { AddStep } from "./Palette";
import { FitOnOpen, MIN_ZOOM } from "./WorkflowEditorFit";
import { nodeTypes, type StepData, type StepNode } from "./nodes";

interface Size {
  width: number;
  height: number;
}

interface CanvasProps {
  definition: WorkflowDefinition;
  problems: Problem[];
  selectedId: NodeId | null;
  names: Pick<StepData, "triggerNames" | "taskNames" | "workflowNames" | "workflowStepNames">;
  /** Bumping this forgets manual positions and lays the graph out again. */
  tidyVersion: number;
  onSelect: (id: NodeId | null) => void;
  /** The one connection that's selected, if there is one. */
  onSelectEdge: (id: string | null) => void;
  onChange: (definition: WorkflowDefinition) => void;
  /** Floats over the canvas's top-left corner. */
  toolbox?: (onAdd: AddStep) => ReactNode;
  /** Floats down the canvas's right side. */
  side?: ReactNode;
}

function Canvas({
  definition,
  problems,
  selectedId,
  names,
  tidyVersion,
  onSelect,
  onSelectEdge,
  onChange,
  toolbox,
  side,
}: CanvasProps) {
  const flow = useReactFlow<StepNode>();
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [card, setCard] = useState<HTMLElement | null>(null);
  const [pending, setPending] = useState<{ source: string; port: string; point: Position } | null>(
    null,
  );
  const [measured, setMeasured] = useState<Map<NodeId, Size>>(new Map());
  // Where a person dragged or dropped a step. Cleared by Tidy up; the graph
  // itself never stores positions.
  const [moved, setMoved] = useState<{ version: number; positions: Map<NodeId, Position> }>({
    version: tidyVersion,
    positions: new Map(),
  });
  const manual = useMemo(
    () => (moved.version === tidyVersion ? moved.positions : new Map<NodeId, Position>()),
    [moved, tidyVersion],
  );
  const [selectedEdges, setSelectedEdges] = useState<Set<string>>(new Set());
  // The step under the pointer: its edges in and out light up.
  const [hovered, setHovered] = useState<NodeId | null>(null);

  // Deterministic in the graph's structure, so property edits don't move anything.
  const laidOut = useMemo(() => layout(definition), [definition]);

  const stepLabels = useMemo(
    () => Object.fromEntries(definition.nodes.map((node) => [node.id, node.label])),
    [definition.nodes],
  );

  const nodes = useMemo<StepNode[]>(
    () =>
      definition.nodes.map((node) => {
        const size = measured.get(node.id);
        const base: StepNode = {
          id: node.id,
          type: "step",
          position: manual.get(node.id) ?? laidOut.get(node.id) ?? { x: 0, y: 0 },
          selected: node.id === selectedId,
          deletable: node.body.kind !== "planning",
          data: {
            node,
            problems: problems
              .filter((problem) => problem.nodeId === node.id)
              .map((p) => p.message),
            triggerNames: names.triggerNames,
            taskNames: names.taskNames,
            ...(names.workflowNames !== undefined ? { workflowNames: names.workflowNames } : {}),
            ...(names.workflowStepNames !== undefined
              ? { workflowStepNames: names.workflowStepNames }
              : {}),
            stepLabels,
            targetLabel:
              definition.target.kind === "trigger_stream"
                ? "Runs in the triggering or selected stream"
                : definition.target.kind === "new_stream"
                  ? "Runs in a new stream"
                  : "Runs in the chosen stream",
          },
        };
        return size === undefined ? base : { ...base, measured: size };
      }),
    [
      definition.nodes,
      definition.target,
      laidOut,
      manual,
      measured,
      names,
      problems,
      selectedId,
      stepLabels,
    ],
  );

  const edges = useMemo<Edge[]>(() => {
    const byId = new Map(definition.nodes.map((node) => [node.id, node]));
    return definition.edges.map((edge) => {
      const source = byId.get(edge.from);
      const ports = source === undefined ? [] : outputPorts(source.body);
      const port = ports.find((candidate) => candidate.id === edge.port);
      const danger = port?.tone === "danger";
      // The hovered and the selected step light up their edges in and out.
      const lit = [hovered, selectedId].some(
        (id) => id !== null && (edge.from === id || edge.to === id),
      );
      const color = danger ? "var(--danger)" : lit ? "var(--text-muted)" : "var(--border-strong)";
      const built: Edge = {
        id: edge.id,
        source: edge.from,
        sourceHandle: edge.port,
        target: edge.to,
        // S-curves forward; a loop back up goes round the outside (edges.tsx).
        type: "flow",
        selected: selectedEdges.has(edge.id),
        style: {
          stroke: color,
          strokeWidth: lit ? 2 : 1.5,
          strokeDasharray: danger ? "5 4" : undefined,
        },
        // Lit edges draw over the rest.
        zIndex: lit ? 1 : 0,
      };
      const limit = loopLimit(definition, edge.id);
      const name = ports.length > 1 ? port?.label : undefined;
      const label = limit === null ? name : `${name ?? "Again"} · up to ${String(limit.maxRounds)}`;
      return label === undefined ? built : { ...built, label };
    });
  }, [definition, hovered, selectedEdges, selectedId]);

  const onNodesChange = useCallback(
    (changes: NodeChangeset<StepNode>) => {
      const selecting = changes.getByType("select").some((change) => change.selected);
      for (const change of changes) {
        switch (change.type) {
          case "dimensions":
            if (change.dimensions) {
              const next = change.dimensions;
              setMeasured((previous) => new Map(previous).set(change.id, next));
            }
            break;
          case "position":
            if (change.position) {
              const next = change.position;
              setMoved((previous) => ({
                version: tidyVersion,
                positions: new Map(previous.version === tidyVersion ? previous.positions : []).set(
                  change.id,
                  next,
                ),
              }));
            }
            break;
          case "select":
            if (change.selected) onSelect(change.id);
            else if (!selecting && selectedId === change.id) onSelect(null);
            break;
          case "remove":
          case "add":
          case "replace":
          case "data":
          case "update":
            break;
        }
      }
    },
    [onSelect, selectedId, tidyVersion],
  );

  const onEdgesChange = useCallback((changes: EdgeChangeset) => {
    setSelectedEdges((previous) => {
      const next = new Set(previous);
      for (const change of changes.getByType("select")) {
        if (change.selected) next.add(change.id);
        else next.delete(change.id);
      }
      return next;
    });
  }, []);

  const onConnect = useCallback(
    (connection: Connection) => {
      onChange(
        connect(
          definition,
          connection.source,
          connection.sourceHandle ?? "next",
          connection.target,
        ),
      );
    },
    [definition, onChange],
  );

  const isValidConnection = useCallback<IsValidConnection>(
    (connection) => {
      if (connection.source === connection.target) return false;
      const target = definition.nodes.find((node) => node.id === connection.target);
      return target !== undefined && target.body.kind !== "trigger";
    },
    [definition],
  );

  const addStep: AddStep = (kind, point, shared) => {
    const step = newNode(kind);
    const node =
      shared === undefined
        ? step
        : fillShared(
            { ...step, shared: { nodeId: shared.id, revision: shared.revision, overrides: [] } },
            shared,
          );
    if (point !== undefined) {
      const position = flow.screenToFlowPosition(point);
      setMoved((previous) => ({
        version: tidyVersion,
        positions: new Map(previous.version === tidyVersion ? previous.positions : []).set(
          node.id,
          { x: position.x - 130, y: position.y - 30 },
        ),
      }));
    }
    const next = addNode(definition, node, pending?.source ?? selectedId);
    onChange(pending === null ? next : connect(next, pending.source, pending.port, node.id));
    setPending(null);
    onSelect(node.id);
  };

  return (
    <>
      <ReactFlow<StepNode>
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        connectionLineType={ConnectionLineType.SimpleBezier}
        onNodesChange={onNodesChange}
        onEdgesChange={onEdgesChange}
        onConnect={onConnect}
        onConnectEnd={(event, connection) => {
          if (connection.isValid || connection.fromHandle?.type !== "source") return;
          const target = event.target;
          if (!(target instanceof Element) || !target.classList.contains("react-flow__pane"))
            return;
          const pointer = "changedTouches" in event ? event.changedTouches.item(0) : event;
          if (pointer === null || connection.fromNode === null) return;
          setPending({
            source: connection.fromNode.id,
            port: connection.fromHandle.id ?? "next",
            point: { x: pointer.clientX, y: pointer.clientY },
          });
        }}
        isValidConnection={isValidConnection}
        onDelete={({ nodes, edges }) => {
          const removedNodes = new Set(nodes.map((node) => node.id));
          onChange(
            removeParts(
              definition,
              [...removedNodes],
              edges.map((edge) => edge.id),
            ),
          );
          if (edges.length > 0) onSelectEdge(null);
          if (selectedId !== null && removedNodes.has(selectedId)) onSelect(null);
        }}
        onNodeMouseEnter={(_event, node) => {
          setHovered(node.id);
        }}
        onNodeMouseLeave={() => {
          setHovered(null);
        }}
        onEdgeClick={(_event, edge) => {
          onSelect(null);
          onSelectEdge(edge.id);
        }}
        // A click that moves a little is still a click.
        paneDragThreshold={4}
        onPaneClick={() => {
          onSelectEdge(null);
          onSelect(null);
        }}
        minZoom={MIN_ZOOM}
        maxZoom={1.5}
        deleteKeyCode={["Backspace", "Delete"]}
        proOptions={{ hideAttribution: true }}
        className="workflow-flow"
      >
        <Background gap={20} size={1} />
        <FitOnOpen card={card} left={menu} tidyVersion={tidyVersion} />
        {toolbox !== undefined && (
          <Panel ref={setMenu} position="top-left">
            {toolbox(addStep)}
          </Panel>
        )}
        {side !== undefined && (
          <Panel ref={setCard} position="top-right" className="workflow-side-panel">
            {side}
          </Panel>
        )}
      </ReactFlow>
      <Modal
        open={pending !== null}
        onClose={() => {
          setPending(null);
        }}
        title="Add a node"
      >
        <div className="workflow-palette-grid">
          {addableKinds(definition)
            .filter((option) => option !== "trigger")
            .map((option) => (
              <button
                key={option}
                type="button"
                className="workflow-palette-item"
                onClick={() => {
                  if (pending !== null) addStep(option, pending.point);
                }}
              >
                {NODE_KIND_LABEL[option]}
              </button>
            ))}
        </div>
      </Modal>
    </>
  );
}

export function WorkflowCanvas(props: CanvasProps) {
  return (
    <ReactFlowProvider>
      <Canvas {...props} />
    </ReactFlowProvider>
  );
}
