import {
  Background,
  Handle,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";

interface Size {
  width: number;
  height: number;
}

import { useMemo, useState } from "react";

import "@xyflow/react/dist/style.css";

import type { ReadinessCategory } from "../../bindings/ReadinessCategory";
import type { StreamWorkflowStage } from "../../bindings/StreamWorkflowStage";
import type { StreamWorkflowTemplate } from "../../bindings/StreamWorkflowTemplate";
import { workflowRowTops } from "../../lib/workflow/fit";
import { ClockIcon, PersonIcon, RobotIcon } from "../Icons";
import { edgeTypes } from "./edges";
import { FitWorkflowCanvas, MIN_ZOOM } from "./StreamWorkflowFit";

export const WORKFLOW_TITLE: Record<StreamWorkflowTemplate, string> = {
  deliver: "Fallback workflow",
  review: "Review a teammate’s PR",
};

export const STAGE_LABEL: Record<StreamWorkflowStage, string> = {
  planning: "Planning",
  implement: "Work",
  local_review: "Review locally",
  create_pull_request: "Open the pull request",
  pull_request: "Pull request",
  revise: "Fix and push",
  merge: "Done",
  findings: "Finish with findings",
  checkout: "Check out the pull request",
  review: "Test or review locally",
  share: "Inspect findings and decide what to share",
  edit_branch: "Edit the author’s branch",
  waiting_for_author: "Waiting for the author",
  finished: "Review finished",
};

export type StageId = StreamWorkflowStage;

const DETAILS: Record<StageId, string> = {
  planning: "Gather evidence and decide whether a code change is needed.",
  implement: "Make changes in this stream.",
  local_review: "Inspect the diff and address findings before opening the pull request.",
  create_pull_request: "Open the change on GitHub.",
  pull_request: "Open, update, or respond to the pull request.",
  revise: "Make the fixes and push them. The new revision goes back through review and CI.",
  merge: "Finish or merge the change.",
  findings: "Record what you learned and finish.",
  checkout: "Bring the author’s branch into a local worktree.",
  review: "Run checks or review the change locally.",
  share: "Decide which findings to share. Comment, approve, or request changes on GitHub.",
  waiting_for_author: "The author has the next move. Review again when they push a new revision.",
  finished: "Finish your review of the pull request.",
  edit_branch: "Start an editing session on the author’s branch by explicit choice.",
};

/** Maps any tracked deliver stage onto the minimal 3-step fallback graph. */
export function fallbackStage(stage: StreamWorkflowStage | null): StreamWorkflowStage | null {
  switch (stage) {
    case "planning":
    case "implement":
    case "local_review":
    case "create_pull_request":
      return "implement";
    case "pull_request":
    case "revise":
      return "pull_request";
    case "merge":
    case "findings":
      return "merge";
    case null:
    case "checkout":
    case "review":
    case "share":
    case "edit_branch":
    case "waiting_for_author":
    case "finished":
      return stage;
  }
}

export function stageLabel(stage: StageId, reviewAgain = false, merged = false) {
  if (stage === "review" && reviewAgain) return "Re-review the new revision";
  if (stage === "merge" && merged) return "Merged";
  return STAGE_LABEL[stage];
}

type Kind = "agent_task" | "human_review" | "direct_action" | "wait" | "end";
type StageLayout = [stage: StageId, kind: Kind, column: number, row: number];
type Path = [from: StageId, to: StageId, label?: string];

const GRAPHS: Record<StreamWorkflowTemplate, { stages: StageLayout[]; paths: Path[] }> = {
  deliver: {
    stages: [
      ["implement", "agent_task", 0, 0],
      ["pull_request", "human_review", 0, 1],
      ["merge", "end", 0, 2],
    ],
    paths: [
      ["implement", "pull_request"],
      ["pull_request", "merge"],
    ],
  },
  review: {
    stages: [
      ["checkout", "direct_action", 0, 0],
      ["review", "agent_task", 0, 1],
      ["share", "human_review", 0, 2],
      ["edit_branch", "agent_task", 1.1, 2],
      ["finished", "end", 0, 3],
      ["waiting_for_author", "wait", 1, 3],
    ],
    paths: [
      ["checkout", "review"],
      ["review", "share"],
      ["review", "edit_branch", "Choose to edit"],
      ["edit_branch", "review", "Review edits"],
      ["share", "finished", "Finish review"],
      ["share", "waiting_for_author", "Request changes"],
      ["waiting_for_author", "review", "GitHub update"],
    ],
  },
};

const AGENT_STAGES = new Set<StageId>([
  "implement",
  "local_review",
  "pull_request",
  "revise",
  "review",
  "edit_branch",
]);

export function StageActors({ stage }: { stage: StageId }) {
  return (
    <div className="stream-workflow-actors">
      {stage === "waiting_for_author" ? (
        <span className="stream-workflow-actor">
          <ClockIcon /> Author’s turn
        </span>
      ) : (
        <span className="stream-workflow-actor">
          <PersonIcon /> You
        </span>
      )}
      {AGENT_STAGES.has(stage) && (
        <span className="stream-workflow-actor">
          <RobotIcon /> Agent on click
        </span>
      )}
    </div>
  );
}

type StageNode = Node<
  {
    stage: StageId;
    kind: Kind;
    label: string;
    current: boolean;
    status: ReadinessCategory;
    incoming: boolean;
    outgoing: StageId[];
  },
  "stage"
>;

function StageCard({ data, selected }: NodeProps<StageNode>) {
  return (
    <div
      className={`workflow-step stream-workflow-node${selected ? " workflow-step-selected" : ""}`}
      data-kind={data.kind}
      aria-current={data.current ? "step" : undefined}
      data-status={data.current ? data.status : undefined}
    >
      {data.incoming && (
        <Handle type="target" position={Position.Top} className="workflow-handle" />
      )}
      <div className="workflow-step-head">
        <StageActors stage={data.stage} />
        {data.current && <span className="stream-workflow-current">Current</span>}
      </div>
      <div className="workflow-step-label">{data.label}</div>
      {data.outgoing.map((target, index) => (
        <Handle
          key={target}
          id={target}
          type="source"
          position={Position.Bottom}
          className="workflow-handle"
          style={{ left: `${String(((index + 1) / (data.outgoing.length + 1)) * 100)}%` }}
        />
      ))}
    </div>
  );
}

const nodeTypes = { stage: StageCard };

export function StreamWorkflowGraph({
  template,
  current,
  status,
  selected,
  onSelect,
  reviewAgain = false,
  merged = false,
}: {
  template: StreamWorkflowTemplate;
  current: StreamWorkflowStage | null;
  status: ReadinessCategory;
  selected: StageId | null;
  onSelect?: (stage: StageId | null) => void;
  reviewAgain?: boolean;
  merged?: boolean;
}) {
  // React Flow treats a new node object as a new node: without its measured
  // size it hides the node and drops its handles until it's measured again.
  // So build nodes only when what they show changes, and carry their sizes.
  const [measured, setMeasured] = useState<Partial<Record<string, Size>>>({});
  const nodes = useMemo(() => {
    const graph = GRAPHS[template];
    const placed = workflowRowTops(
      graph.stages.map(([stage, kind, column, row]) => ({
        stage,
        kind,
        column,
        row,
        height: measured[stage]?.height ?? 0,
      })),
    );
    return placed.map<StageNode>(({ stage, kind, column, top }) => {
      const label = stageLabel(stage, reviewAgain, merged);
      const size = measured[stage];
      return {
        id: stage,
        type: "stage",
        position: { x: column * 300, y: top },
        ...(size === undefined ? {} : { measured: size }),
        selected: stage === selected,
        ariaLabel: stage === current ? `${label}, current stage` : label,
        data: {
          stage,
          kind,
          label,
          current: stage === current,
          status,
          incoming: graph.paths.some(([, target]) => target === stage),
          outgoing: graph.paths.filter(([source]) => source === stage).map(([, target]) => target),
        },
      };
    });
  }, [current, measured, merged, reviewAgain, selected, status, template]);
  const edges = useMemo(() => {
    const highlight = selected ?? current;
    return GRAPHS[template].paths.map<Edge>(([source, target, label]) => {
      const active = highlight === source;
      return {
        id: `${source}-${target}`,
        source,
        sourceHandle: target,
        target,
        type: "flow",
        ...(label === undefined ? {} : { label, ariaLabel: label }),
        selectable: false,
        style: {
          stroke: active
            ? selected === null
              ? "var(--workflow-current-color)"
              : "var(--focus)"
            : "var(--border-strong)",
          strokeWidth: active ? 2 : 1.5,
        },
        zIndex: active ? 1 : 0,
      };
    });
  }, [current, selected, template]);
  return (
    <div
      className="workflow-canvas stream-workflow-canvas"
      data-status={status}
      aria-label={WORKFLOW_TITLE[template]}
    >
      <ReactFlow<StageNode>
        key={template}
        className="workflow-flow"
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        edgeTypes={edgeTypes}
        nodesDraggable={false}
        nodesConnectable={false}
        elementsSelectable={onSelect !== undefined}
        deleteKeyCode={null}
        edgesFocusable={false}
        ariaLabelConfig={{
          "node.a11yDescription.default":
            onSelect === undefined ? "" : "Press Enter or Space to inspect this stage.",
        }}
        onPaneClick={() => {
          onSelect?.(null);
        }}
        onNodeClick={(_event, node) => {
          onSelect?.(node.data.stage);
        }}
        onNodesChange={(changes) => {
          const sizes = changes
            .getByType("dimensions")
            .flatMap((change) =>
              change.dimensions !== undefined ? [[change.id, change.dimensions] as const] : [],
            );
          if (sizes.length > 0)
            setMeasured((previous) => {
              const changed = sizes.filter(
                ([id, size]) =>
                  !(previous[id]?.width === size.width && previous[id].height === size.height),
              );
              return changed.length === 0
                ? previous
                : { ...previous, ...Object.fromEntries(changed) };
            });
          const node = changes.getByType("select").find((change) => change.selected);
          if (node !== undefined) {
            const stage = nodes.find(({ id }) => id === node.id)?.data.stage;
            if (stage !== undefined) onSelect?.(stage);
          }
        }}
        minZoom={MIN_ZOOM}
        proOptions={{ hideAttribution: true }}
      >
        <Background gap={20} size={1} />
        <FitWorkflowCanvas />
      </ReactFlow>
    </div>
  );
}

/** What a stage is for, in one line. */
export function stageDetail(stage: StageId) {
  return DETAILS[stage];
}
