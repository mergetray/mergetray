import { lazy, Suspense, type ReactNode } from "react";

import { useWorkflows } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import type { WorkflowId } from "../bindings/WorkflowId";
import { automateTab, type AutomateTab } from "../lib/workflow/automate";
import { Badge } from "./Badge";
import { Spinner } from "./Spinner";
import { Tabs } from "./Tabs";
import { useScrolledHead } from "./useScrolledHead";

const WorkflowsPanel = lazy(() =>
  import("./workflow/WorkflowsPanel").then((module) => ({ default: module.WorkflowsPanel })),
);
const NodesPanel = lazy(() =>
  import("./workflow/NodesPanel").then((module) => ({ default: module.NodesPanel })),
);
const AttachedWorkflows = lazy(() =>
  import("./workflow/AttachedWorkflows").then((module) => ({ default: module.AttachedWorkflows })),
);

const TABS = [
  { value: "workflows", label: "Workflows" },
  { value: "routines", label: "Routines" },
  { value: "nodes", label: "Nodes" },
] as const;

const descriptions = {
  workflows:
    "Workflows guide the steps in an existing stream and allow you to automate repeated tasks.",
  routines: "A routine creates a new stream and runs its own steps there.",
  nodes: "Use these in workflows or routines.",
} satisfies Record<AutomateTab, string>;

export function AutomateHome({
  chrome = null,
  tab,
  onTab,
  onOpenWorkflow,
  onSelectStream,
}: {
  chrome?: ReactNode;
  tab: AutomateTab;
  onTab: (tab: AutomateTab) => void;
  onOpenWorkflow: (id: WorkflowId) => void;
  onSelectStream: (id: StreamId) => void;
}) {
  const head = useScrolledHead();
  const saved = useWorkflows().data ?? [];
  const attention = (area: AutomateTab) =>
    saved
      .filter(({ workflow }) => automateTab(workflow.definition) === area)
      .reduce((count, view) => count + view.attentionCount, 0);
  const hasTriggeredStreamWorkflows = saved.some(
    ({ workflow }) => automateTab(workflow.definition) === "workflows",
  );
  const panel =
    tab === "routines" ? (
      <WorkflowsPanel
        area={tab}
        description={descriptions[tab]}
        onOpen={onOpenWorkflow}
        onSelectStream={onSelectStream}
      />
    ) : null;
  return (
    <div className="main-content">
      <div ref={head} className="sticky-head">
        <header className="stream-header" data-tauri-drag-region>
          <div className="page-title-with-chrome">
            {chrome}
            <h1 className="stream-title">Automate</h1>
          </div>
        </header>
        <Tabs
          value={tab}
          onChange={onTab}
          label="Automate area"
          size="page"
          className="full-bleed-line"
          items={TABS.map((item) => {
            const count = attention(item.value);
            return { ...item, badge: count > 0 ? <Badge tone="warning">{count}</Badge> : null };
          })}
        />
      </div>
      <Suspense fallback={<Spinner label="Loading" />}>
        {tab === "workflows" ? (
          <>
            <AttachedWorkflows description={descriptions.workflows} onOpen={onOpenWorkflow} />
            {hasTriggeredStreamWorkflows && (
              <WorkflowsPanel
                area="workflows"
                description="Triggered workflows that run inside a stream."
                onOpen={onOpenWorkflow}
                onSelectStream={onSelectStream}
              />
            )}
          </>
        ) : tab === "routines" ? (
          panel
        ) : (
          <NodesPanel
            description={descriptions.nodes}
            onOpenWorkflows={() => {
              onTab("workflows");
            }}
          />
        )}
      </Suspense>
    </div>
  );
}
