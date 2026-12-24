/**
 * Workflows for the browser preview, seeded with the examples. Loosely
 * follows the core: `validate` here stands in for `workflows/validate.rs`
 * only so the preview works without Rust, and `mockWorkflows.test.ts` holds it
 * to the same fixture as the core's tests.
 */
import type { SharedNode } from "../bindings/SharedNode";
import type { SharedNodeSettings } from "../bindings/SharedNodeSettings";
import type { SharedNodeView } from "../bindings/SharedNodeView";
import { fillShared } from "../lib/workflow/shared";
import type { RuleId } from "../bindings/RuleId";
import type { CallToAction } from "../bindings/CallToAction";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { NodeBody } from "../bindings/NodeBody";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Workflow } from "../bindings/Workflow";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowProblem } from "../bindings/WorkflowProblem";
import type { WorkflowState } from "../bindings/WorkflowState";
import type { WorkflowStage } from "../bindings/WorkflowStage";
import type { WorkflowRun } from "../bindings/WorkflowRun";
import type { WorkflowRunId } from "../bindings/WorkflowRunId";
import type { WorkflowView } from "../bindings/WorkflowView";
import type { WorkflowMemory } from "../bindings/WorkflowMemory";
import type { StreamId } from "../bindings/StreamId";
import { WORKFLOW_STAGE_LABELS } from "../lib/workflow/placement";
import type { FailWith } from "./backend";
import { exampleWorkflows } from "./mockWorkflowExamples";

interface WorkflowHost {
  fail: FailWith;
  repositoryExists: (id: RepositoryId) => boolean;
}

type WorkflowAction = Extract<
  Action,
  {
    type:
      | "create_workflow"
      | "edit_workflow"
      | "enable_workflow"
      | "pause_workflow"
      | "delete_workflow_memory"
      | "archive_workflow"
      | "start_workflow_in_stream"
      | "run_workflow_now"
      | "retry_workflow_run"
      | "cancel_workflow_run"
      | "review_workflow_run"
      | "answer_workflow_review";
  }
>;

interface Port {
  id: string;
  label: string;
  required: boolean;
}

function outputPorts(body: NodeBody): Port[] {
  switch (body.kind) {
    case "trigger":
      return [{ id: "next", label: "Fired", required: true }];
    case "agent_task":
      return [
        { id: "next", label: "Finished", required: true },
        { id: "failed", label: "Failed", required: false },
      ];
    case "direct_action":
      return [
        { id: "next", label: "Done", required: true },
        { id: "failed", label: "Failed", required: false },
      ];
    case "wait":
      return [{ id: "next", label: "Then", required: true }];
    case "branch":
      return [
        ...body.conditions.map(({ id, label }) => ({ id, label, required: true })),
        { id: "otherwise", label: "Otherwise", required: true },
      ];
    case "human_review":
      return body.choices.map(({ id, label }) => ({
        id,
        label,
        required: true,
      }));
    case "check":
      return [
        ...body.checks.map(({ id, label }) => ({ id, label, required: true })),
        { id: "otherwise", label: "Otherwise", required: true },
      ];
    case "your_turn":
      return [
        body.task === "respond_to_pull_request"
          ? { id: "merged", label: "Merged", required: true }
          : { id: "next", label: "Done", required: true },
        ...(body.task === "open_pull_request"
          ? []
          : [{ id: "closed", label: "Closed", required: false }]),
      ];
    case "planning":
      return [{ id: "build", label: "Build", required: true }];
    case "end":
      return [];
  }
}

function providedVariables(body: NodeBody): string[] {
  switch (body.kind) {
    case "trigger":
      return body.bindings;
    case "agent_task":
      return body.outputs;
    case "human_review":
      return body.answerVariable === null ? [] : [body.answerVariable];
    case "direct_action":
    case "wait":
    case "branch":
    case "planning":
    case "check":
    case "your_turn":
    case "end":
      return [];
  }
}

function variablesBefore(definition: WorkflowDefinition, nodeId: string): string[] {
  const ancestors = new Set<string>();
  const queue = [nodeId];
  while (queue.length > 0) {
    const current = queue.shift();
    for (const edge of definition.edges) {
      if (edge.to !== current || ancestors.has(edge.from)) continue;
      ancestors.add(edge.from);
      queue.push(edge.from);
    }
  }
  const variables = new Set<string>();
  for (const node of definition.nodes) {
    if (!ancestors.has(node.id)) continue;
    for (const variable of providedVariables(node.body)) variables.add(variable);
  }
  return [...variables];
}

const PLACEHOLDER = /\{\{\s*([A-Za-z_][A-Za-z0-9_]*)\s*\}\}/g;

function placeholders(text: string): string[] {
  const found: string[] = [];
  for (const match of text.matchAll(PLACEHOLDER)) {
    const name = match[1];
    if (name !== undefined && !found.includes(name)) found.push(name);
  }
  return found;
}

function reachableFrom(definition: WorkflowDefinition, start: string): Set<string> {
  const seen = new Set<string>();
  const queue = [start];
  while (queue.length > 0) {
    const current = queue.shift();
    if (current === undefined || seen.has(current)) continue;
    seen.add(current);
    for (const edge of definition.edges) if (edge.from === current) queue.push(edge.to);
  }
  return seen;
}

function hasHotLoop(definition: WorkflowDefinition): boolean {
  const paces = (body: NodeBody) =>
    body.kind === "agent_task" || body.kind === "wait" || body.kind === "human_review";
  const pacing = new Set(
    definition.nodes.filter((node) => paces(node.body)).map((node) => node.id),
  );
  const outgoing = new Map<string, string[]>();
  for (const edge of definition.edges) {
    if (pacing.has(edge.from) || pacing.has(edge.to)) continue;
    outgoing.set(edge.from, [...(outgoing.get(edge.from) ?? []), edge.to]);
  }
  const state = new Map<string, "visiting" | "done">();
  const visit = (id: string): boolean => {
    const current = state.get(id);
    if (current === "visiting") return true;
    if (current === "done") return false;
    state.set(id, "visiting");
    for (const next of outgoing.get(id) ?? []) if (visit(next)) return true;
    state.set(id, "done");
    return false;
  };
  return definition.nodes.some((node) => visit(node.id));
}

function unconnectedPorts(definition: WorkflowDefinition): WorkflowProblem[] {
  return definition.nodes.flatMap((node) =>
    outputPorts(node.body)
      .filter(
        (port) =>
          port.required &&
          !definition.edges.some((edge) => edge.from === node.id && edge.port === port.id),
      )
      .map((port) => ({ nodeId: node.id, message: `Connect “${port.label}” to the next step.` })),
  );
}

export function validate(definition: WorkflowDefinition): WorkflowProblem[] {
  const problems: WorkflowProblem[] = [];
  if (definition.attached) {
    const { attached } = definition;
    if (definition.nodes.length === 0 && attached.stateActions.length === 0) {
      problems.push({
        nodeId: null,
        message: "Add flow steps or at least one state action.",
      });
    }
    if (definition.nodes.length > 0) {
      const starts = new Map<WorkflowStage, number>();
      for (const node of definition.nodes) {
        const place = attached.nodes[node.id];
        if (place)
          starts.set(place.stage, (starts.get(place.stage) ?? 0) + Number(place.startsStage));
      }
      for (const [stage, count] of starts) {
        if (count !== 1)
          problems.push({
            nodeId: null,
            message: `${WORKFLOW_STAGE_LABELS[stage]} needs one starting step.`,
          });
      }
    }
    const flowIds = new Set(definition.nodes.map((node) => node.id));
    for (const rule of attached.stateActions) {
      if (rule.thenNode != null && !flowIds.has(rule.thenNode)) {
        problems.push({
          nodeId: rule.id,
          message: "Choose an existing flow step to continue to, or leave it unset.",
        });
      }
      if (
        rule.node.body.kind === "agent_task" &&
        rule.node.body.taskDefinitionId === null &&
        rule.node.body.instructions.trim() === ""
      ) {
        problems.push({
          nodeId: rule.id,
          message: "Choose a task or write instructions.",
        });
      }
    }
    for (const edge of definition.edges) {
      const from = definition.nodes.find((node) => node.id === edge.from);
      const to = definition.nodes.find((node) => node.id === edge.to);
      if (
        edge.port === "closed" &&
        from !== undefined &&
        outputPorts(from.body).some((port) => port.id === "closed") &&
        to?.body.kind !== "end"
      ) {
        problems.push({ nodeId: edge.from, message: "Connect “Closed” to an end step." });
      }
    }
    return [...problems, ...unconnectedPorts(definition)];
  }
  if (definition.overallDurationMinutes === 0)
    problems.push({ nodeId: null, message: "Overall duration must be at least one minute." });
  if (
    definition.failurePolicy === "retry_until_deadline" &&
    definition.overallDurationMinutes == null
  )
    problems.push({ nodeId: null, message: "Retry until deadline needs an overall duration." });

  const byId = new Map(definition.nodes.map((node) => [node.id, node]));

  if (
    definition.repositoryIds.length === 0 &&
    !definition.nodes.some(
      (node) => node.body.kind === "trigger" && node.body.source.kind === "person_started",
    )
  ) {
    problems.push({ nodeId: null, message: "Choose a repository." });
  }
  if (definition.target.kind === "stream" && definition.repositoryIds.length > 1) {
    problems.push({ nodeId: null, message: "A fixed stream needs a single repository." });
  }
  if (
    definition.target.kind === "trigger_stream" &&
    !definition.nodes.some(
      (node) =>
        node.body.kind === "trigger" &&
        (node.body.source.kind === "pull_request_merged" ||
          node.body.source.kind === "merge_queue_rejected" ||
          node.body.source.kind === "pr_condition" ||
          node.body.source.kind === "person_started" ||
          node.body.source.kind === "manual"),
    )
  ) {
    problems.push({
      nodeId: null,
      message: "The selected stream needs a person, PR event, or PR condition trigger.",
    });
  }
  const triggers = definition.nodes.filter((node) => node.body.kind === "trigger");
  const trigger = triggers[0];
  if (trigger === undefined) {
    problems.push({ nodeId: null, message: "Add a trigger to start the workflow." });
  }
  for (const extra of triggers.slice(1)) {
    problems.push({ nodeId: extra.id, message: "A workflow has one trigger. Remove this one." });
  }
  for (const edge of definition.edges) {
    if (byId.get(edge.to)?.body.kind === "trigger") {
      problems.push({ nodeId: edge.from, message: "Nothing can lead back into the trigger." });
    }
    const source = byId.get(edge.from);
    if (source && !outputPorts(source.body).some((port) => port.id === edge.port)) {
      problems.push({ nodeId: source.id, message: `“${edge.port}” is not a port of this step.` });
    }
  }
  if (trigger !== undefined) {
    const reachable = reachableFrom(definition, trigger.id);
    for (const node of definition.nodes) {
      if (!reachable.has(node.id)) {
        problems.push({ nodeId: node.id, message: "Not connected to the trigger." });
      }
    }
  }
  problems.push(...unconnectedPorts(definition));
  if (!definition.nodes.some((node) => node.body.kind === "end")) {
    problems.push({ nodeId: null, message: "Add an end so runs can finish." });
  }
  if (hasHotLoop(definition)) {
    problems.push({
      nodeId: null,
      message: "A loop needs an agent task, a wait, or a human review step so it can't spin.",
    });
  }
  for (const node of definition.nodes) {
    const { body } = node;
    if (node.maxIterations === 0) {
      problems.push({ nodeId: node.id, message: "Iteration limit must be at least one." });
    }
    const missing = (name: string) =>
      problems.push({
        nodeId: node.id,
        message: `“${name}” is not provided by any earlier step.`,
      });
    switch (body.kind) {
      case "agent_task": {
        if (body.taskDefinitionId === null && body.instructions.trim() === "") {
          problems.push({ nodeId: node.id, message: "Choose a task or write instructions." });
        }
        const available = variablesBefore(definition, node.id);
        for (const name of placeholders(body.instructions)) {
          if (
            !available.includes(name) &&
            !body.prompt?.parameters.some((parameter) => parameter === name)
          )
            missing(`{{${name}}}`);
        }
        break;
      }
      case "branch": {
        if (body.conditions.length === 0) {
          problems.push({ nodeId: node.id, message: "Add at least one condition." });
        }
        const ids = body.conditions.map((condition) => condition.id);
        if (ids.some((id) => id === "" || id === "otherwise") || new Set(ids).size < ids.length) {
          problems.push({ nodeId: node.id, message: "Each condition needs its own id." });
        }
        const available = variablesBefore(definition, node.id);
        for (const condition of body.conditions) {
          if (condition.variable.trim() === "") {
            problems.push({
              nodeId: node.id,
              message: `“${condition.label}” needs a variable to look at.`,
            });
          } else if (!available.includes(condition.variable)) {
            missing(condition.variable);
          }
        }
        break;
      }
      case "human_review":
        if (body.choices.length === 0) {
          problems.push({ nodeId: node.id, message: "Give the reviewer at least one choice." });
        }
        if (
          body.choices.some((choice) => choice.id === "") ||
          new Set(body.choices.map((choice) => choice.id)).size !== body.choices.length
        )
          problems.push({ nodeId: node.id, message: "Each choice needs its own id." });
        if (body.choices.some((choice) => choice.label.trim() === ""))
          problems.push({ nodeId: node.id, message: "Give every choice a label." });
        break;
      case "wait":
        if (body.until.kind === "duration" && body.until.minutes < 1) {
          problems.push({ nodeId: node.id, message: "Wait at least one minute." });
        }
        if (body.until.kind === "webhook" && body.until.triggerId === null) {
          problems.push({ nodeId: node.id, message: "Choose a webhook trigger." });
        }
        break;
      case "trigger":
        if (body.source.kind === "webhook" && body.source.triggerId === null) {
          problems.push({ nodeId: node.id, message: "Choose a webhook trigger." });
        }
        break;
      case "planning":
      case "check":
      case "your_turn":
      case "direct_action":
        break;
      case "end":
        if (body.resolveStream && body.handoff != null) {
          problems.push({
            nodeId: node.id,
            message: "An end step can't mark the stream done and hand off to a workflow.",
          });
        }
        break;
    }
  }
  // An unfinished drawing has already been told what to connect.
  if (problems.length === 0) {
    const finishes = new Set(
      definition.nodes.filter((node) => node.body.kind === "end").map((node) => node.id),
    );
    const queue = [...finishes];
    while (queue.length > 0) {
      const current = queue.shift();
      for (const edge of definition.edges) {
        if (edge.to !== current || finishes.has(edge.from)) continue;
        finishes.add(edge.from);
        queue.push(edge.from);
      }
    }
    for (const node of definition.nodes) {
      if (!finishes.has(node.id)) {
        problems.push({ nodeId: node.id, message: "Runs that reach this step can't finish." });
      }
    }
  }
  return problems;
}

function starter(repositoryId: RepositoryId | null, timeZone: string): WorkflowDefinition {
  return {
    id: crypto.randomUUID(),
    name: "Untitled routine",
    repositoryIds: repositoryId === null ? [] : [repositoryId],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes: [
      {
        id: "trigger",
        label: "Trigger",
        body: {
          kind: "trigger",
          source: {
            kind: "schedule",
            schedule: {
              kind: "weekly",
              days: ["monday", "tuesday", "wednesday", "thursday", "friday"],
              time: "09:00",
            },
            timeZone,
          },
          bindings: [],
        },
      },
      {
        id: "end",
        label: "End",
        body: { kind: "end", outcome: "succeeded", resolveStream: false },
      },
    ],
    edges: [],
  };
}

export function mockWorkflows({ fail, repositoryExists }: WorkflowHost) {
  const workflows: Workflow[] = [];
  const sharedNodes: SharedNode[] = [];
  const usesOf = (nodeId: string): SharedNodeView["usedBy"] =>
    workflows.flatMap(({ definition, state }) => {
      const steps = [
        ...definition.nodes,
        ...(definition.attached?.stateActions.map((rule) => rule.node) ?? []),
      ];
      return steps.flatMap(({ id, shared }) =>
        shared?.nodeId === nodeId
          ? [
              {
                workflowId: definition.id,
                workflowName: definition.name,
                stepId: id,
                state,
                overrides: shared.overrides,
              },
            ]
          : [],
      );
    });
  const fillStep = (step: WorkflowDefinition["nodes"][number]) => {
    const node = sharedNodes.find(({ id }) => id === step.shared?.nodeId);
    return node === undefined ? step : fillShared(step, node);
  };
  const filled = (definition: WorkflowDefinition): WorkflowDefinition => ({
    ...definition,
    nodes: definition.nodes.map(fillStep),
    ...(definition.attached === undefined
      ? {}
      : {
          attached: {
            ...definition.attached,
            stateActions: definition.attached.stateActions.map((rule) => ({
              ...rule,
              node: fillStep(rule.node),
            })),
          },
        }),
  });
  const runs: WorkflowRun[] = [];
  const requests = new Map<string, WorkflowRunId>();
  const runById = (id: WorkflowRunId) =>
    runs.find((run) => run.id === id) ??
    fail({ kind: "not_found", message: "Workflow run does not exist." });
  const makeRun = (
    workflow: Workflow,
    at: number,
    repositoryId: RepositoryId | null = null,
  ): WorkflowRun => ({
    repositoryId,
    id: crypto.randomUUID(),
    workflowId: workflow.definition.id,
    revision: workflow.revision,
    definition: structuredClone(workflow.definition),
    tasks: [],
    provider: "codex",
    status: "queued",
    cursor: workflow.definition.nodes.find((node) => node.body.kind === "trigger")?.id ?? "trigger",
    variables: {},
    streamId:
      workflow.definition.target.kind === "stream" ? workflow.definition.target.streamId : null,
    triggeringEvent: null,
    trigger: "manual",
    retryOf: null,
    scheduledFor: null,
    queuedAt: at,
    finishedAt: null,
    detail: null,
    steps: [],
    stopRequested: null,
    conditionKey: null,
    waitEventCursor: null,
    result: null,
    needsAttention: false,
    reviewedAt: null,
  });
  const memory: WorkflowMemory[] = [];

  const view = (workflow: Workflow): WorkflowView => ({
    workflow: structuredClone({ ...workflow, definition: filled(workflow.definition) }),
    problems: validate(filled(workflow.definition)),
    runs: structuredClone(
      runs.filter((run) => run.workflowId === workflow.definition.id).toReversed(),
    ),
    nextDueAt: null,
    health: {
      lastPassAt: null,
      lastError: null,
      queued: runs.filter((run) => run.status === "queued").length,
    },
    attentionCount: runs.filter(
      (run) => run.workflowId === workflow.definition.id && run.needsAttention,
    ).length,
    memory: structuredClone(
      memory.filter((note) =>
        runs.some((run) => run.id === note.runId && run.workflowId === workflow.definition.id),
      ),
    ),
  });
  const find = (id: WorkflowId) =>
    workflows.find((workflow) => workflow.definition.id === id) ??
    fail({ kind: "not_found", message: `Workflow ${id} does not exist` });
  const live = (id: WorkflowId) => {
    const workflow = find(id);
    if (workflow.state === "archived")
      fail({ kind: "invalid", message: "This workflow is archived." });
    return workflow;
  };
  const runnable = (definition: WorkflowDefinition) => {
    const problems = validate(definition);
    if (problems.length > 0)
      fail({ kind: "invalid", message: problems.map((problem) => problem.message).join(" ") });
  };
  const moved = (workflow: Workflow, state: WorkflowState, at: number): ActionOutcome => {
    workflow.state = state;
    workflow.stateReason = null;
    workflow.updatedAt = at;
    return { type: "workflow_saved", workflow: structuredClone(workflow) };
  };

  return {
    importDraft(definition: WorkflowDefinition, at: number): Workflow {
      const workflow: Workflow = {
        definition: structuredClone(definition),
        revision: 1,
        state: "draft",
        stateReason: null,
        startedAt: null,
        createdAt: at,
        updatedAt: at,
      };
      workflows.push(workflow);
      return structuredClone(workflow);
    },
    actions(
      streamId: StreamId,
      repositoryId: RepositoryId | null,
      rule: RuleId,
      provider: SessionProvider = "codex",
    ): CallToAction[] {
      return workflows
        .filter(
          ({ definition, state }) =>
            state === "enabled" &&
            (definition.repositoryIds.length === 0 ||
              (repositoryId !== null && definition.repositoryIds.includes(repositoryId))) &&
            definition.nodes.some(
              (node) =>
                node.body.kind === "trigger" &&
                node.body.source.kind === "person_started" &&
                node.body.source.rule === rule,
            ),
        )
        .map(({ definition }) => ({
          kind: "run_action",
          name: definition.name,
          action: {
            type: "start_workflow_in_stream",
            streamId,
            workflowId: definition.id,
            provider,
          },
        }));
    },
    sharedNodes: (): SharedNodeView[] =>
      structuredClone(
        sharedNodes
          .filter((node) => node.archivedAt === undefined)
          .map((node) => ({ node, usedBy: usesOf(node.id) })),
      ),
    saveSharedNode(
      id: string | null,
      expectedRevision: number | null,
      settings: SharedNodeSettings,
      at: number,
    ): SharedNode {
      const existing = sharedNodes.find((node) => node.id === id);
      if (existing === undefined) {
        const node = {
          id: crypto.randomUUID(),
          revision: 1,
          settings,
          createdAt: at,
          updatedAt: at,
        };
        sharedNodes.push(node);
        return structuredClone(node);
      }
      if (existing.archivedAt !== undefined)
        fail({ kind: "invalid", message: "Archived shared nodes cannot be edited." });
      if (existing.revision !== expectedRevision)
        fail({
          kind: "invalid",
          message: "This node changed since you opened it. Reload it, then try again.",
        });
      existing.settings = settings;
      existing.revision += 1;
      existing.updatedAt = at;
      return structuredClone(existing);
    },
    archiveSharedNode(id: string, at: number): SharedNode {
      const existing = sharedNodes.find((node) => node.id === id);
      if (!existing) return fail({ kind: "not_found", message: "Shared node not found." });
      if (existing.archivedAt !== undefined)
        fail({ kind: "invalid", message: "This shared node is already archived." });
      if (usesOf(id).some(({ state }) => state !== "archived"))
        fail({
          kind: "invalid",
          message:
            "This shared node is still used by an unarchived workflow. Unlink or archive those workflows first.",
        });
      existing.archivedAt = at;
      existing.updatedAt = at;
      return structuredClone(existing);
    },
    list: () => workflows.map((workflow) => ({ ...view(workflow), runs: [], memory: [] })),
    history: (streamId: StreamId) =>
      structuredClone(runs.filter((run) => run.streamId === streamId).toReversed()),
    pending: (streamId: StreamId) =>
      runs.filter((run) => run.streamId === streamId && run.needsAttention),
    get: (id: WorkflowId) => view(find(id)),
    /** Adds the examples for a repository. */
    seed(repositoryId: RepositoryId, at: number) {
      for (const definition of exampleWorkflows(repositoryId)) {
        workflows.push({
          definition,
          revision: 1,
          state: "draft",
          stateReason: null,
          startedAt: null,
          createdAt: at,
          updatedAt: at,
        });
      }
    },
    seedResult(streamId: StreamId, at: number) {
      const workflow = workflows[0];
      if (!workflow) return;
      const run: WorkflowRun = {
        id: crypto.randomUUID(),
        workflowId: workflow.definition.id,
        revision: workflow.revision,
        definition: structuredClone(workflow.definition),
        tasks: [],
        provider: "codex",
        status: "attention",
        cursor: "audit-end",
        variables: {},
        streamId,
        repositoryId: workflow.definition.repositoryIds[0] ?? null,
        triggeringEvent: null,
        trigger: "scheduled",
        retryOf: null,
        scheduledFor: at,
        queuedAt: at,
        finishedAt: at + 60_000,
        detail: null,
        steps: [],
        stopRequested: null,
        conditionKey: null,
        waitEventCursor: null,
        result:
          "Checked the dependencies. Safe updates are ready. The next major version changes the authentication API and needs your review.",
        needsAttention: true,
        reviewedAt: null,
      };
      runs.push(run);
      memory.push({
        runId: run.id,
        repositoryId: run.repositoryId,
        recordedAt: at + 60_000,
        did: "Checked dependency updates",
        takeaway: "Major authentication update needs review",
        learned: "The next major version changes the authentication API",
        nextStep: "Review the migration guide",
      });
    },
    handle(action: WorkflowAction, at: number): ActionOutcome {
      switch (action.type) {
        case "start_workflow_in_stream": {
          const workflow = live(action.workflowId);
          runnable(workflow.definition);
          if (workflow.state !== "enabled")
            return fail({
              kind: "invalid",
              message: "This workflow is not available in this stream.",
            });
          const run = makeRun(workflow, at);
          run.streamId = action.streamId;
          run.provider = action.provider;
          if (action.commentIds) run.variables["local_comment_ids"] = action.commentIds;
          runs.push(run);
          return { type: "workflow_run_updated", run: structuredClone(run) };
        }
        case "run_workflow_now":
        case "retry_workflow_run": {
          const original = action.type === "retry_workflow_run" ? runById(action.runId) : null;
          const workflow = live(
            action.type === "run_workflow_now"
              ? action.workflowId
              : runById(action.runId).workflowId,
          );
          const key = `${workflow.definition.id}:${action.requestId}`;
          const existing = requests.get(key);
          if (existing !== undefined)
            return { type: "workflow_run_updated", run: structuredClone(runById(existing)) };
          if (original === null) {
            if (workflow.state !== "enabled" && workflow.state !== "draft")
              fail({ kind: "invalid", message: "Run now needs an enabled or draft workflow." });
            runnable(workflow.definition);
            if (workflow.definition.target.kind === "trigger_stream")
              fail({
                kind: "invalid",
                message:
                  "This workflow runs in the stream its trigger came from, so it can't be run by hand.",
              });
          } else if (!["failed", "interrupted", "cancelled"].includes(original.status))
            fail({
              kind: "invalid",
              message: "Only a failed, interrupted, or cancelled run can be retried.",
            });
          const [first, ...others] = workflow.definition.repositoryIds;
          const run = makeRun(workflow, at, first ?? null);
          if (original !== null)
            Object.assign(run, {
              definition: structuredClone(original.definition),
              revision: original.revision,
              streamId: original.streamId,
              repositoryId: original.repositoryId,
              tasks: structuredClone(original.tasks),
              trigger: "retry",
              retryOf: original.id,
            });
          runs.push(run);
          if (original === null) runs.push(...others.map((id) => makeRun(workflow, at, id)));
          requests.set(key, run.id);
          return { type: "workflow_run_updated", run: structuredClone(run) };
        }
        case "cancel_workflow_run": {
          const run = runById(action.runId);
          if (!["queued", "preparing", "running", "waiting", "review"].includes(run.status))
            fail({ kind: "invalid", message: "This workflow run already finished." });
          run.status = "cancelled";
          run.finishedAt = at;
          run.detail = "Cancelled.";
          return { type: "workflow_run_updated", run: structuredClone(run) };
        }
        case "answer_workflow_review":
          return fail({
            kind: "invalid",
            message: "Workflow review execution requires the native core.",
          });
        case "review_workflow_run": {
          const run =
            runs.find((run) => run.id === action.runId) ??
            fail({ kind: "not_found", message: "Workflow run does not exist." });
          if (run.status === "review") {
            run.status = "cancelled";
            run.finishedAt = at;
            run.detail = "Human review dismissed without an answer.";
          }
          run.needsAttention = false;
          run.reviewedAt ??= at;
          return { type: "workflow_run_updated", run: structuredClone(run) };
        }
        case "create_workflow": {
          if (action.repositoryId !== null && !repositoryExists(action.repositoryId))
            fail({ kind: "invalid", message: "That repository isn't registered." });
          const workflow: Workflow = {
            definition: starter(action.repositoryId, action.timeZone),
            revision: 1,
            state: "draft",
            stateReason: null,
            startedAt: null,
            createdAt: at,
            updatedAt: at,
          };
          workflows.push(workflow);
          return { type: "workflow_saved", workflow: structuredClone(workflow) };
        }
        case "edit_workflow": {
          const workflow = live(action.definition.id);
          if (workflow.revision !== action.expectedRevision)
            fail({
              kind: "invalid",
              message: "This workflow changed in another editor. Reopen it before saving.",
            });
          const name = action.definition.name.trim();
          if (name === "") fail({ kind: "invalid", message: "A workflow needs a name." });
          const definition = { ...structuredClone(action.definition), name };
          if (JSON.stringify(definition) === JSON.stringify(workflow.definition))
            return { type: "workflow_saved", workflow: structuredClone(workflow) };
          if (workflow.state === "enabled") {
            try {
              runnable(definition);
            } catch (error) {
              const detail = error instanceof Error ? error.message : "";
              fail({ kind: "invalid", message: `Pause this workflow to save that. ${detail}` });
            }
          }
          workflow.definition = definition;
          workflow.revision += 1;
          workflow.updatedAt = at;
          return { type: "workflow_saved", workflow: structuredClone(workflow) };
        }
        case "enable_workflow": {
          const workflow = live(action.workflowId);
          if (workflow.state === "enabled")
            return { type: "workflow_saved", workflow: structuredClone(workflow) };
          runnable(workflow.definition);
          return moved(workflow, "enabled", at);
        }
        case "pause_workflow": {
          const workflow = find(action.workflowId);
          if (workflow.state !== "enabled")
            fail({ kind: "invalid", message: "Only an enabled workflow can be paused." });
          return moved(workflow, "paused", at);
        }
        case "delete_workflow_memory": {
          const index = memory.findIndex((note) => note.runId === action.runId);
          const run = runs.find((entry) => entry.id === action.runId);
          if (index < 0 || !run) return fail({ kind: "invalid", message: "Memory not found." });
          memory.splice(index, 1);
          return { type: "workflow_run_updated", run: structuredClone(run) };
        }
        case "archive_workflow": {
          const workflow = find(action.workflowId);
          for (const run of runs) {
            if (
              run.workflowId !== action.workflowId ||
              !["queued", "waiting", "review"].includes(run.status)
            )
              continue;
            run.status = "cancelled";
            run.stopRequested = "cancel";
            run.finishedAt = at;
            run.needsAttention = false;
            run.detail = "Cancelled: the workflow was archived.";
            const step = run.steps.at(-1);
            if (step?.status === "running") {
              step.status = "failed";
              step.finishedAt = at;
              step.detail = run.detail;
            }
          }
          if (workflow.state === "archived")
            return { type: "workflow_saved", workflow: structuredClone(workflow) };
          return moved(workflow, "archived", at);
        }
      }
    },
  };
}
