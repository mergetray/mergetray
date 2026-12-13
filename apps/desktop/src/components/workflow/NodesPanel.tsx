import { TextInput } from "../TextInput";
import { useState } from "react";

import { apiErrorOf } from "../../api";
import { useSharedNodes, useTriggers } from "../../api/queries";
import { TASK_PURPOSES } from "../../lib/workflow/purposes";
import { nodeUse } from "../../lib/workflow/shared";
import { Badge } from "../Badge";
import { Button } from "../Button";
import { EmptyState } from "../EmptyState";
import { ErrorNotice } from "../ErrorNotice";
import { PlusIcon } from "../Icons";
import { Menu } from "../Menu";
import { SegmentedControl } from "../SegmentedControl";
import { Spinner } from "../Spinner";
import { NewTriggerDialog, TriggersPanel } from "../TriggersPanel";
import { SharedNodeDialog } from "./SharedNodeDialog";

type NodeType = "all" | "agent" | "trigger";
interface Open {
  type: "agent" | "trigger";
  /** `null` for a new one. */
  id: string | null;
}

/** Automate → Nodes: every shared node once, whatever uses it. */
export function NodesPanel({
  description,
  onOpenWorkflows,
}: {
  description: string;
  onOpenWorkflows: () => void;
}) {
  const agents = useSharedNodes();
  const triggers = useTriggers();
  const [type, setType] = useState<NodeType>("all");
  const [search, setSearch] = useState("");
  const [open, setOpen] = useState<Open | null>(null);
  const close = () => {
    setOpen(null);
  };
  const error = agents.error ?? triggers.error;
  if (error) return <ErrorNotice error={apiErrorOf(error)} />;
  if (agents.data === undefined || triggers.data === undefined)
    return <Spinner label="Loading nodes" />;

  if (open?.type === "trigger" && open.id !== null)
    return (
      <>
        <Button variant="ghost" onClick={close}>
          Back to Nodes
        </Button>
        <TriggersPanel triggerId={open.id} onOpenWorkflows={onOpenWorkflows} />
      </>
    );

  const rows = [
    ...agents.data.map(({ node, usedBy }) => ({
      id: node.id,
      type: "agent" as const,
      name: node.settings.name,
      // Tells apart nodes with the same name and different prompts.
      detail: node.settings.purpose === null ? "Custom task" : TASK_PURPOSES[node.settings.purpose],
      use: nodeUse(usedBy),
    })),
    ...triggers.data.map(({ trigger, workflows }) => ({
      id: trigger.id,
      type: "trigger" as const,
      name: trigger.definition.name,
      detail: null,
      use: {
        used:
          workflows.length === 0
            ? "Not used yet"
            : `Used in ${String(workflows.length)} ${workflows.length === 1 ? "workflow" : "workflows"}`,
        overridden: null,
      },
    })),
  ]
    .filter(
      (row) =>
        (type === "all" || row.type === type) &&
        row.name.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()),
    )
    .sort((a, b) => a.name.localeCompare(b.name));

  const totalNodes = agents.data.length + triggers.data.length;
  const emptyTitle =
    totalNodes === 0
      ? "No nodes yet"
      : search.trim() !== ""
        ? "No matching nodes"
        : type === "agent"
          ? "No agent nodes yet"
          : type === "trigger"
            ? "No trigger nodes yet"
            : "No nodes yet";

  return (
    <div className="settings-panel">
      <header className="automate-panel-head">
        <p className="m-0 text-[var(--text-muted)]">{description}</p>
        <Menu
          variant="solid"
          size="standard"
          align="end"
          label={
            <>
              <PlusIcon /> New node
            </>
          }
          items={[
            {
              label: "Agent",
              onSelect: () => {
                setOpen({ type: "agent", id: null });
              },
            },
            {
              label: "Trigger",
              onSelect: () => {
                setOpen({ type: "trigger", id: null });
              },
            },
          ]}
        />
      </header>
      <div className="automate-filter-bar">
        <SegmentedControl
          label="Type"
          value={type}
          onChange={setType}
          options={[
            { value: "all", label: `All (${totalNodes})` },
            { value: "agent", label: `Agents (${agents.data.length})` },
            { value: "trigger", label: `Triggers (${triggers.data.length})` },
          ]}
        />
        <TextInput
          type="search"
          size="standard"
          fill={false}
          label="Search nodes"
          placeholder="Search nodes"
          value={search}
          onChange={setSearch}
        />
      </div>
      {rows.length === 0 ? (
        <EmptyState size="panel" title={emptyTitle} />
      ) : (
        <ul className="node-list">
          {rows.map((row) => (
            <li key={row.id}>
              <button
                type="button"
                onClick={() => {
                  setOpen({ type: row.type, id: row.id });
                }}
              >
                <span className="node-list-name">{row.name}</span>
                <Badge tone="muted">{row.type === "agent" ? "Agent" : "Trigger"}</Badge>
                <span className="detail-empty">{row.detail}</span>
                <span className="detail-empty">
                  {row.use.used}
                  {row.use.overridden !== null && ` · ${row.use.overridden}`}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      {open?.type === "agent" && (
        <SharedNodeDialog
          key={open.id}
          view={agents.data.find(({ node }) => node.id === open.id) ?? null}
          onClose={close}
        />
      )}
      {open?.type === "trigger" && (
        <NewTriggerDialog
          onClose={close}
          onCreated={(id) => {
            setOpen({ type: "trigger", id });
          }}
        />
      )}
    </div>
  );
}
