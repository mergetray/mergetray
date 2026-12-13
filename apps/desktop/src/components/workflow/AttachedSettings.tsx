import type { AttachedWorkflowSummary } from "../../bindings/AttachedWorkflowSummary";
import type { RepositoryView } from "../../bindings/RepositoryView";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import { defaultRepositories, repositoryLabel } from "../../lib/repository";
import type { Problem } from "../../lib/workflow/model";
import { stopsForYou } from "../../lib/workflow/placement";
import { toggleFlowCanvas } from "../../lib/workflow/stateActions";
import { streamCount, workflowStatus } from "../../lib/workflow/status";
import { Button } from "../Button";
import { Field } from "../Field";
import { Select } from "../Select";
import { StreamSection } from "../StreamSection";
import { ProblemList } from "./ProblemList";

/** A workflow you attach to streams: where it stops, and what uses it. */
export function AttachedSettings({
  definition,
  summary,
  problems,
  repositories,
  editable,
  onChange,
}: {
  /** What's being edited, so it says where this version would stop. */
  definition: WorkflowDefinition;
  summary: AttachedWorkflowSummary | undefined;
  problems: Problem[];
  repositories: RepositoryView[];
  editable: boolean;
  onChange: (definition: WorkflowDefinition) => void;
}) {
  const stops = stopsForYou(definition);
  const stateActionCount = definition.attached?.stateActions.length ?? 0;
  const hasFlow = definition.nodes.length > 0;
  return (
    <div className="stream-workflow-details">
      <StreamSection>
        <h2 className="stream-workflow-heading">{definition.name}</h2>
        {summary && <p className="detail-empty">{workflowStatus(summary).detail}</p>}
      </StreamSection>
      {problems.length > 0 && (
        <StreamSection title={`${String(problems.length)} to fix`}>
          <ProblemList definition={definition} problems={problems} />
        </StreamSection>
      )}
      <StreamSection>
        <Field label="Repository" help="Which streams can use it.">
          <Select
            label="Repository"
            fill
            disabled={!editable}
            value={definition.repositoryIds.at(0) ?? ""}
            options={[
              { value: "", label: "Any repository" },
              ...repositories.map(({ repository }) => ({
                value: repository.id,
                label: repositoryLabel(repository),
              })),
            ]}
            onChange={(repositoryId) => {
              onChange({ ...definition, repositoryIds: repositoryId === "" ? [] : [repositoryId] });
            }}
          />
        </Field>
      </StreamSection>
      {editable && (
        <StreamSection title="Flow graph">
          {hasFlow ? (
            <div className="flex flex-col gap-2">
              <p className="detail-empty">
                Guides streams through staged steps from planning to pull request.
              </p>
              {stateActionCount > 0 && (
                <Button
                  size="compact"
                  variant="outline"
                  onClick={() => {
                    onChange(toggleFlowCanvas(definition, false));
                  }}
                >
                  Remove flow steps
                </Button>
              )}
            </div>
          ) : (
            <div className="flex flex-col gap-2">
              <p className="detail-empty">State actions only. No staged flow graph.</p>
              <Button
                size="compact"
                variant="outline"
                onClick={() => {
                  onChange(toggleFlowCanvas(definition, true));
                }}
              >
                Add flow steps
              </Button>
            </div>
          )}
        </StreamSection>
      )}
      {stops.length > 0 && (
        <StreamSection title="Stops for you">
          <ul className="stream-workflow-activity">
            {stops.map((stop) => (
              <li key={stop}>{stop}</li>
            ))}
          </ul>
        </StreamSection>
      )}
      <StreamSection title="State actions">
        <p>
          {stateActionCount === 0
            ? "None"
            : stateActionCount === 1
              ? "1 rule"
              : `${String(stateActionCount)} rules`}
        </p>
      </StreamSection>
      {summary && (
        <>
          <StreamSection title="Used by">
            <p>{streamCount(summary.activeStreams)}</p>
          </StreamSection>
          <StreamSection title="Default for your streams">
            <p>
              {defaultRepositories(repositories, summary.defaultFor).join(", ") ||
                "No repositories"}
            </p>
          </StreamSection>
          <StreamSection title="Default for teammate PRs">
            <p>
              {defaultRepositories(repositories, summary.reviewDefaultFor).join(", ") ||
                "No repositories"}
            </p>
          </StreamSection>
        </>
      )}
    </div>
  );
}
