import { WEBSITE_DEMO } from "../../lib/websiteDemo";
import {
  Background,
  Controls,
  Handle,
  Position,
  ReactFlow,
  useReactFlow,
  useViewportStore,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import { useLayoutEffect, useMemo, useRef } from "react";

import "@xyflow/react/dist/style.css";

import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import { frameStep, stepFrameBounds } from "../../lib/workflow/dock";
import { layout } from "../../lib/workflow/layout";
import { outputPorts } from "../../lib/workflow/model";
import { startsItself } from "../../lib/workflow/placement";
import {
  ArrowRightIcon,
  BranchIcon,
  CheckIcon,
  ClockIcon,
  LightbulbIcon,
  MergeIcon,
  PersonIcon,
  PlayIcon,
  RobotIcon,
} from "../Icons";
import { edgeTypes } from "./edges";

type StepNode = Node<
  { node: WorkflowNode; automatic: boolean; current: boolean; start: boolean; stream: boolean },
  "step"
>;

/** Who does the step, and whether it starts on its own. */
function Actor({ node, automatic }: { node: WorkflowNode; automatic: boolean }) {
  switch (node.body.kind) {
    case "agent_task":
      return (
        <span className="stream-workflow-actor">
          {automatic ? "Agent, automatic" : "Agent on click"}
        </span>
      );
    case "planning":
    case "your_turn":
      return <span className="stream-workflow-actor">You</span>;
    case "check":
      // An automatic check is part of the agent loop, so it reads like the agent steps.
      return (
        <span className="stream-workflow-actor">
          {automatic ? "Agent, automatic" : "Checked automatically"}
        </span>
      );
    case "trigger":
    case "branch":
    case "direct_action":
    case "wait":
    case "human_review":
    case "end":
      return null;
  }
}

/**
 * The step's icon: what kind of step it is. A stream's workflow ends in a merged
 * pull request; a routine's doesn't, so its end is a plain finish.
 */
function StepIcon({
  node,
  stream,
  automatic,
}: {
  node: WorkflowNode;
  stream: boolean;
  automatic: boolean;
}) {
  switch (node.body.kind) {
    case "planning":
      return <LightbulbIcon />;
    case "agent_task":
      return <RobotIcon />;
    case "your_turn":
    case "human_review":
      return <PersonIcon />;
    case "check":
      return automatic ? <RobotIcon /> : <CheckIcon />;
    case "end":
      return stream ? <MergeIcon /> : <CheckIcon />;
    case "trigger":
      return <PlayIcon />;
    case "branch":
      return <BranchIcon />;
    case "direct_action":
      return <ArrowRightIcon />;
    case "wait":
      return <ClockIcon />;
  }
}

/** A stream graph card: an icon tile beside the actor line and the title, on one line each. */
const CARD_WIDTH = 280;
const CARD_HEIGHT = 56;

function StepCard({ data, selected }: NodeProps<StepNode>) {
  const ports = outputPorts(data.node.body);
  return (
    <div
      className={`workflow-step stream-workflow-node attached-workflow-node${selected ? " workflow-step-selected" : ""}`}
      data-kind={data.node.body.kind}
      data-automatic={data.automatic && data.node.body.kind !== "end" ? "" : undefined}
      aria-current={data.current ? "step" : undefined}
    >
      {!data.start && <Handle type="target" position={Position.Top} className="workflow-handle" />}
      <span className="attached-workflow-tile" aria-hidden="true">
        <StepIcon node={data.node} stream={data.stream} automatic={data.automatic} />
      </span>
      <div className="attached-workflow-text">
        <div className="workflow-step-head">
          <div className="stream-workflow-actors">
            <Actor node={data.node} automatic={data.automatic} />
          </div>
          {data.current && <span className="stream-workflow-current">Current</span>}
        </div>
        <div className="workflow-step-label" title={data.node.label}>
          {data.node.label}
        </div>
      </div>
      {ports.map((port, index) => (
        <Handle
          key={port.id}
          id={port.id}
          type="source"
          position={Position.Bottom}
          className="workflow-handle"
          style={{ left: `${String(((index + 1) / (ports.length + 1)) * 100)}%` }}
        />
      ))}
    </div>
  );
}

const nodeTypes = { step: StepCard };

const cardSize = () => ({ width: CARD_WIDTH, height: CARD_HEIGHT });

/** A connection's name, and its round limit if it loops back. */
function edgeLabel(definition: WorkflowDefinition, edge: WorkflowDefinition["edges"][number]) {
  const source = definition.nodes.find((node) => node.id === edge.from);
  const ports = source === undefined ? [] : outputPorts(source.body);
  const limit = definition.attached?.loops[edge.id];
  const name =
    edge.port === "otherwise"
      ? "Review again"
      : ports.length > 1 && edge.port !== "next"
        ? ports.find((port) => port.id === edge.port)?.label
        : undefined;
  if (limit === undefined) return name;
  return `${name ?? "Again"} · up to ${String(limit.maxRounds)}`;
}

function nodeRect(node: StepNode) {
  return {
    x: node.position.x,
    y: node.position.y,
    width: node.measured?.width ?? node.width ?? CARD_WIDTH,
    height: node.measured?.height ?? node.height ?? CARD_HEIGHT,
  };
}

/**
 * Keeps the focused step (selected, or current) and its immediate outgoing
 * branches in view at a readable size inside the unobstructed canvas. Frames
 * immediately on first paint and smoothly on resize or step change.
 */
function ShowCurrent({
  step,
  outgoing,
  top,
}: {
  step: string;
  outgoing: readonly string[];
  top: boolean;
}) {
  const { setCenter, getNode, viewportInitialized } = useReactFlow<StepNode>();
  const width = useViewportStore((store) => store.width);
  const height = useViewportStore((store) => store.height);
  const shown = useRef(false);
  useLayoutEffect(() => {
    const node = getNode(step);
    if (!viewportInitialized || width === 0 || height === 0 || node === undefined) return;
    const neighbors = outgoing.flatMap((id) => {
      const target = getNode(id);
      return target === undefined ? [] : [nodeRect(target)];
    });
    const view = frameStep(stepFrameBounds(nodeRect(node), neighbors), { width, height }, top);
    // The website's demo glides between steps; the app keeps up with you.
    const glide = WEBSITE_DEMO ? 1400 : 150;
    void setCenter(view.x, view.y, { zoom: view.zoom, duration: shown.current ? glide : 0 });
    shown.current = true;
  }, [getNode, height, outgoing, setCenter, step, top, viewportInitialized, width]);
  return null;
}

export function AttachedWorkflowGraph({
  definition,
  current: cursor,
  selected,
  onSelect,
}: {
  definition: WorkflowDefinition;
  /** The step a stream is on, or the end step once it's finished. `null` without a stream. */
  current: string | null;
  selected: string | null;
  onSelect: (id: string | null) => void;
}) {
  const positions = useMemo(() => layout(definition, cardSize), [definition]);
  const nodes = useMemo(
    () =>
      definition.nodes.map<StepNode>((node) => {
        const current = node.id === cursor;
        return {
          id: node.id,
          type: "step",
          selected: node.id === selected,
          position: positions.get(node.id) ?? { x: 0, y: 0 },
          // Its size up front, so a new status doesn't hide it while it's measured.
          ...cardSize(),
          ariaLabel: current ? `${node.label}, current step` : node.label,
          data: {
            node,
            automatic: startsItself(definition, node.id),
            current,
            start: node.id === definition.attached?.start || node.body.kind === "trigger",
            stream: definition.attached !== undefined,
          },
        };
      }),
    [cursor, definition, positions, selected],
  );
  const edges = useMemo(
    () =>
      definition.edges.map<Edge>((edge) => {
        const active = edge.from === cursor;
        const label = edgeLabel(definition, edge);
        return {
          id: edge.id,
          source: edge.from,
          sourceHandle: edge.port,
          target: edge.to,
          type: "flow",
          ...(label === undefined ? {} : { label, ariaLabel: label }),
          selectable: false,
          style: {
            stroke: active ? "var(--workflow-current-color)" : "var(--border-strong)",
            strokeWidth: active ? 2 : 1.5,
          },
          zIndex: active ? 1 : 0,
        };
      }),
    [cursor, definition],
  );
  const focus = selected ?? cursor ?? definition.attached?.start ?? "";
  const focusTop = (selected ?? cursor) === null || focus === definition.attached?.start;
  const focusOutgoing = useMemo(
    () => definition.edges.filter((edge) => edge.from === focus).map((edge) => edge.to),
    [definition.edges, focus],
  );
  return (
    <div className="workflow-canvas stream-workflow-canvas" aria-label={definition.name}>
      <ReactFlow<StepNode>
        className="workflow-flow"
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        nodesDraggable={false}
        nodesConnectable={false}
        ariaLabelConfig={{
          "node.a11yDescription.default": "Press Enter or Space to inspect this step.",
        }}
        onNodeClick={(_, node) => {
          onSelect(node.id);
        }}
        onPaneClick={() => {
          onSelect(null);
        }}
        onNodesChange={(changes) => {
          for (const change of changes.getByType("select")) {
            if (change.selected) onSelect(change.id);
          }
        }}
        deleteKeyCode={null}
        edgesFocusable={false}
        proOptions={{ hideAttribution: true }}
        minZoom={0.3}
      >
        <ShowCurrent step={focus} outgoing={focusOutgoing} top={focusTop} />
        <Background gap={20} size={1} />
        <Controls showInteractive={false} />
      </ReactFlow>
    </div>
  );
}
