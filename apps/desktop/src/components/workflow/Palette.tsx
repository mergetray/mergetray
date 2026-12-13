import { useRef, useState } from "react";

import type { SharedNode } from "../../bindings/SharedNode";
import { NODE_KIND_LABEL, type NodeKind } from "../../lib/workflow/model";
import { TASK_PURPOSES } from "../../lib/workflow/purposes";
import { Menu } from "../Menu";
import { Eyebrow } from "../Eyebrow";
import { ChevronIcon } from "../Icons";
import type { Position } from "../../lib/workflow/layout";

/** Adds a step, at a point or using a shared node if it's given. */
export type AddStep = (kind: NodeKind, point?: Position, shared?: SharedNode) => void;

const DESCRIPTIONS: Record<NodeKind, string> = {
  trigger: "What starts a run",
  agent_task: "An agent works in the stream",
  direct_action: "MergeTray does it, no agent",
  wait: "Pause until a time or a fact",
  branch: "Choose a path from variables",
  human_review: "Pause for a person's answer",
  planning: "Waits while you plan",
  check: "Choose a path from facts",
  your_turn: "Waits for you",
  end: "How a run finishes",
};

/** The drawer of node kinds that floats over the canvas. Click adds one; drag places it. */
export function Palette({
  kinds,
  shared,
  onAdd,
}: {
  kinds: readonly NodeKind[];
  shared: readonly SharedNode[];
  onAdd: AddStep;
}) {
  const [open, setOpen] = useState(true);
  const startRef = useRef<Position | null>(null);
  const draggedRef = useRef(false);
  return (
    <div className="workflow-palette">
      <button
        type="button"
        className="workflow-palette-toggle"
        aria-expanded={open}
        onClick={() => {
          setOpen((value) => !value);
        }}
      >
        <Eyebrow>Add a node</Eyebrow>
        <ChevronIcon className={open ? "rotate-90" : ""} />
      </button>
      {open && (
        <>
          <div className="workflow-palette-grid">
            {kinds.map((kind) => (
              <button
                key={kind}
                type="button"
                className="workflow-palette-item"
                data-kind={kind}
                title={DESCRIPTIONS[kind]}
                style={{ touchAction: "none" }}
                onPointerDown={(event) => {
                  if (event.button !== 0) return;
                  startRef.current = { x: event.clientX, y: event.clientY };
                  draggedRef.current = false;
                  event.currentTarget.setPointerCapture(event.pointerId);
                }}
                onPointerUp={(event) => {
                  const start = startRef.current;
                  startRef.current = null;
                  if (
                    start === null ||
                    Math.hypot(event.clientX - start.x, event.clientY - start.y) < 5
                  )
                    return;
                  draggedRef.current = true;
                  const target = document.elementFromPoint(event.clientX, event.clientY);
                  if (target?.closest(".react-flow") && !target.closest(".react-flow__panel"))
                    onAdd(kind, { x: event.clientX, y: event.clientY });
                }}
                onPointerCancel={() => {
                  startRef.current = null;
                  draggedRef.current = true;
                }}
                onClick={(event) => {
                  if (event.detail === 0 || !draggedRef.current) onAdd(kind);
                  draggedRef.current = false;
                }}
              >
                <span className="workflow-palette-dot" />
                <span className="truncate">{NODE_KIND_LABEL[kind]}</span>
              </button>
            ))}
          </div>
          {shared.length > 0 && (
            <div className="workflow-palette-shared">
              <Menu
                size="compact"
                label="Use a shared node"
                items={shared.map((node) => ({
                  label: node.settings.name,
                  ...(node.settings.purpose === null
                    ? {}
                    : { description: TASK_PURPOSES[node.settings.purpose] }),
                  onSelect: () => {
                    onAdd("agent_task", undefined, node);
                  },
                }))}
              />
            </div>
          )}
          <p className="workflow-palette-hint">Drag onto the canvas, or click to add.</p>
        </>
      )}
    </div>
  );
}
