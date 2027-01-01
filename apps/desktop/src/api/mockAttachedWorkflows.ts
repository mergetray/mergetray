/**
 * The browser preview's stand-in for workflows attached to streams. It acts
 * out the shipped ones: the first review finds a problem, and the next is
 * clean. The core's tests cover how they really behave.
 */
import type { Action } from "../bindings/Action";
import type { AgentTaskKind } from "../bindings/AgentTaskKind";
import type { AttachedNode } from "../bindings/AttachedNode";
import type { AttachedWorkflowSummary } from "../bindings/AttachedWorkflowSummary";
import type { AttachedWorkflowView } from "../bindings/AttachedWorkflowView";
import type { CallToAction } from "../bindings/CallToAction";
import type { NodeBody } from "../bindings/NodeBody";
import type { Readiness } from "../bindings/Readiness";
import type { RepositoryWorkflowKind } from "../bindings/RepositoryWorkflowKind";
import type { RuleId } from "../bindings/RuleId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StateActionRule } from "../bindings/StateActionRule";
import type { StreamRun } from "../bindings/StreamRun";
import type { StreamRunChoice } from "../bindings/StreamRunChoice";
import type { StreamStepStatus } from "../bindings/StreamStepStatus";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import type { Workflow } from "../bindings/Workflow";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { WorkflowStage } from "../bindings/WorkflowStage";
import type { WorkflowView } from "../bindings/WorkflowView";
import { stateActionLabel } from "../lib/workflow/stateActions";
import { validate } from "./mockWorkflows";

const MANUAL = "00000000-0000-7002-8000-000000000001";
const SEMI = "00000000-0000-7002-8000-000000000002";
/** The shipped Semi-automatic workflow, for seeding streams that use it. */
export const SEMI_AUTOMATIC_WORKFLOW = SEMI;
const TEAMMATE_PR = "00000000-0000-7002-8000-000000000003";
/** How long a simulated step runs; the website's workflow scene slows it down. */
let STEP_MILLIS = 2500;
/** A check settles at once, unless the scene wants each step seen. */
let CHECK_MILLIS = 0;
/** The website's Streams scene switches workflows at once instead of after the running step. */
let SWITCH_AT_ONCE = false;
export function setMockSwitchAtOnce(atOnce: boolean) {
  SWITCH_AT_ONCE = atOnce;
}
export function setMockStepMillis(millis: number) {
  STEP_MILLIS = millis;
  CHECK_MILLIS = Math.round(millis / 2);
}

/** As in the core (`attached_view::mid_sentence`): "Build" reads "build"
 *  inside a label; acronyms and names keep their capitals. */
function midSentence(label: string): string {
  const firstWord = label.split(/\s+/)[0] ?? "";
  const first = firstWord.charAt(0);
  const rest = firstWord.slice(1);
  if (rest === "" || first === first.toLowerCase() || rest !== rest.toLowerCase()) return label;
  return first.toLowerCase() + label.slice(1);
}

function agent(purpose?: AgentTaskKind, instructions = "Carry out this step."): NodeBody {
  return {
    kind: "agent_task",
    taskDefinitionId: null,
    instructions,
    continueSession: false,
    executionPolicy: { kind: "ordinary" },
    model: null,
    effort: null,
    resultSchema: null,
    outputs: [],
    ...(purpose === undefined ? {} : { purpose }),
  };
}

function stateRule(
  id: string,
  state: RuleId,
  label: string,
  purpose: AgentTaskKind,
  thenNode: string | null,
): StateActionRule {
  return {
    id,
    state,
    automatic: false,
    thenNode,
    timeLimitMinutes: null,
    node: { id, label, body: agent(purpose) },
  };
}

function ownPrStateActions(): StateActionRule[] {
  return [
    stateRule(
      "resolve-conflicts",
      "pr_conflicts",
      "Resolve merge conflicts",
      "resolve_merge_conflicts",
      "pr-review",
    ),
    stateRule(
      "fix-failing-checks",
      "pr_checks_failing",
      "Fix failing checks",
      "fix_failing_checks",
      "pr-review",
    ),
    stateRule(
      "address-changes-requested",
      "pr_changes_requested",
      "Address review",
      "address_review",
      "pr-review",
    ),
    stateRule(
      "address-review-comments",
      "pr_review_comments_open",
      "Address comments",
      "address_review",
      "pr-review",
    ),
    stateRule(
      "merge-base-branch",
      "pr_branch_update_available",
      "Merge base branch",
      "merge_base_branch",
      "pr-review",
    ),
    stateRule(
      "rebase-branch",
      "pr_branch_update_available",
      "Rebase branch",
      "rebase_branch",
      "pr-review",
    ),
    stateRule("pr-agent-re-review", "pr_agent_re_review_needed", "Re-review", "local_review", null),
  ];
}

function shipped(id: string, name: string, automatic: boolean): WorkflowDefinition {
  const check: NodeBody = {
    kind: "check",
    checks: [
      { id: "clean", label: "Clean", fact: "review_clean" },
      { id: "findings", label: "Address findings", fact: "findings_open" },
    ],
  };
  // Semi-automatic archives the stream when its pull request merges.
  const end: NodeBody = { kind: "end", outcome: "succeeded", resolveStream: automatic };
  const fix = agent("address_comments");
  if (automatic && fix.kind === "agent_task") fix.sessionFrom = "build";
  const steps: [string, string, NodeBody, WorkflowStage, boolean, boolean][] = [
    ["planning", "Planning", { kind: "planning" }, "planning", true, false],
    ["build", "Build", agent(), "build", true, automatic],
    ["review", "Agent review", agent("local_review"), "local_review", true, automatic],
    ["check", "Is the review clean?", check, "local_review", false, true],
    ["fix", "Address comments", fix, "local_review", false, automatic],
    [
      "open-pr",
      "Open the pull request",
      { kind: "your_turn", task: "open_pull_request" },
      "local_review",
      false,
      false,
    ],
    [
      "respond",
      "Comments, checks and merging",
      { kind: "your_turn", task: "respond_to_pull_request" },
      "pull_request",
      true,
      false,
    ],
    ["pr-review", "Agent review", agent("local_review"), "pull_request", false, automatic],
    ["pr-check", "Are the fixes clean?", check, "pull_request", false, true],
    ["pr-fix", "Address comments", fix, "pull_request", false, automatic],
    [
      "update-pr",
      "Update the pull request",
      { kind: "your_turn", task: "update_pull_request" },
      "pull_request",
      false,
      false,
    ],
    ["merged", "Merged", end, "done", true, true],
  ];
  const edges: [string, string, string][] = [
    ["planning", "build", "build"],
    ["build", "next", "review"],
    ["review", "next", "check"],
    ["check", "clean", "open-pr"],
    ["check", "findings", "fix"],
    ["check", "otherwise", "review"],
    ["fix", "next", "review"],
    ["open-pr", "next", "respond"],
    ["respond", "merged", "merged"],
    ["pr-review", "next", "pr-check"],
    ["pr-check", "clean", "update-pr"],
    ["pr-check", "findings", "pr-fix"],
    ["pr-check", "otherwise", "pr-review"],
    ["pr-fix", "next", "pr-review"],
    ["update-pr", "next", "respond"],
  ];
  const nodes: Record<string, AttachedNode> = {};
  for (const [step, , , stage, startsStage, auto] of steps)
    nodes[step] = {
      stage,
      startsStage,
      automatic: auto,
      whileChanged: step.startsWith("pr-") || step === "update-pr",
      timeLimitMinutes: null,
    };
  const limit = { maxRounds: 3, stopWithoutProgress: true };
  return {
    id,
    name,
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    attached: {
      start: "planning",
      nodes,
      loops: {
        "check:findings": limit,
        "check:otherwise": limit,
        "pr-check:findings": limit,
        "pr-check:otherwise": limit,
      },
      stateActions: ownPrStateActions(),
    },
    nodes: steps.map(([step, label, body]) => ({ id: step, label, body })),
    edges: edges.map(([from, port, to]) => ({ id: `${from}:${port}`, from, port, to })),
  };
}

function shippedTeammatePr(): WorkflowDefinition {
  return {
    id: TEAMMATE_PR,
    name: "Teammate PR",
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    attached: {
      start: null,
      nodes: {},
      loops: {},
      stateActions: [
        stateRule(
          "review-requested",
          "pr_review_requested_from_you",
          "Review pull request",
          "review_pull_request",
          null,
        ),
        stateRule(
          "rereview-changed",
          "pr_changed_since_your_review",
          "Re-review pull request",
          "review_pull_request",
          null,
        ),
        stateRule(
          "review-available",
          "pr_review_available",
          "Review pull request",
          "review_pull_request",
          null,
        ),
        stateRule(
          "rereview-available",
          "pr_re_review_available",
          "Re-review pull request",
          "review_pull_request",
          null,
        ),
      ],
    },
    nodes: [],
    edges: [],
  };
}

interface Saved {
  workflow: Workflow;
  /** The version streams get, once one is turned on. */
  approved: { revision: number; definition: WorkflowDefinition } | null;
}

function save(definition: WorkflowDefinition, on: boolean): Saved {
  return {
    workflow: {
      definition,
      revision: 1,
      state: on ? "enabled" : "draft",
      stateReason: null,
      startedAt: null,
      createdAt: Date.now(),
      updatedAt: Date.now(),
    },
    approved: on ? { revision: 1, definition: structuredClone(definition) } : null,
  };
}

const WORKFLOWS: Saved[] = [
  save(shipped(MANUAL, "Manual", false), true),
  save(shipped(SEMI, "Semi-automatic", true), true),
  save(shippedTeammatePr(), true),
];

function savedOf(id: string): Saved {
  const found = WORKFLOWS.find(({ workflow }) => workflow.definition.id === id);
  if (found === undefined) throw new Error("This workflow no longer exists.");
  return found;
}

/** The version a stream gets. */
function definitionOf(id: string): WorkflowDefinition {
  const { approved } = savedOf(id);
  if (approved === null) throw new Error("Turn this workflow on before using it.");
  return structuredClone(approved.definition);
}

function matchesRepository(definition: WorkflowDefinition, repositoryId: string | null) {
  return (
    definition.repositoryIds.length === 0 ||
    (repositoryId !== null && definition.repositoryIds.includes(repositoryId))
  );
}

function runCta(name: string, action: Action): CallToAction {
  return { kind: "run_action", name, action };
}

/** As in the core (`attached_view::lead_with_next_step`): when the stream
 *  needs you, the button for the step its header names leads. The preview has
 *  no Flow step or place to fall back to beyond readiness's own, Code, and
 *  GitHub for checks that haven't started. */
export function leadWithNextStep(
  actions: StreamWorkflowAction[],
  { category, rule, target, actions: offered }: Readiness,
): StreamWorkflowAction[] {
  if (category !== "needs_you" || rule === "pr_ready_to_merge") return actions;
  const place: CallToAction =
    rule === "pr_checks_not_started" && target.kind === "pull_request"
      ? { kind: "open_pull_request", number: target.number, url: target.url }
      : { kind: "open_place", name: "Open Code", place: "code" };
  const step = offered.find((item) => item.primary)?.action ?? place;
  // As in the core: an action that is one of readiness's own buttons does
  // its step, whatever its source, so it shows once, as the workflow's.
  const same = (a: CallToAction, b: CallToAction) => JSON.stringify(a) === JSON.stringify(b);
  const own = actions.find((item) => {
    if (offered.some((offer) => offer.primary && same(offer.action, item.action))) return true;
    switch (item.source.kind) {
      case "state_action":
        return item.source.state === rule;
      case "flow_step":
        return (
          rule === "planning" ||
          (item.action.kind === step.kind && item.action.kind !== "run_action")
        );
      case "interrupt":
      case "next_step":
        return true;
    }
  });
  const lead: StreamWorkflowAction = own ?? {
    id: `next:${rule}`,
    label:
      step.kind === "run_action" || step.kind === "open_place" || step.kind === "open_stream"
        ? step.name
        : step.kind === "prepare_pull_request"
          ? "Create PR"
          : step.kind === "update_pull_request"
            ? "Update PR"
            : step.kind === "open_session"
              ? "Open session"
              : step.kind === "open_pull_request"
                ? `Open #${String(step.number)} on GitHub`
                : "Open",
    source: { kind: "next_step", rule },
    action: step,
    primary: true,
    unavailable: null,
    provider: null,
    caution: null,
  };
  return [lead, ...actions.filter((item) => item !== own)].map((item, index) => ({
    ...item,
    primary: index === 0,
  }));
}

export function createAttachedWorkflowsMock(
  changed: () => void,
  /** The pull request's state, which moves a run as it does in the core. */
  pullState: (streamId: string) => "open" | "closed" | "merged" | null,
  isRevising: (streamId: string) => boolean,
  /** Whether an agent is working in the stream; a running step waits for it, as in the core. */
  isWorking: (streamId: string) => boolean,
  /** Whether the stream's repository is on GitHub; without it, pull request steps offer nothing. */
  hasGithubRemote: (streamId: string) => boolean = () => true,
) {
  const runs = new Map<string, StreamRun>();
  const defaults = new Map<string, string>();
  const reviewDefaults = new Map<string, string>();
  function defaultFor(repositoryId: string | null) {
    const chosen = repositoryId === null ? undefined : defaults.get(repositoryId);
    return chosen !== undefined && matchesRepository(definitionOf(chosen), repositoryId)
      ? chosen
      : MANUAL;
  }
  function defaultReviewFor(repositoryId: string | null) {
    const chosen = repositoryId === null ? undefined : reviewDefaults.get(repositoryId);
    return chosen !== undefined && matchesRepository(definitionOf(chosen), repositoryId)
      ? chosen
      : TEAMMATE_PR;
  }
  const reviewed = new Map<string, number>();

  const hasFlow = (definition: WorkflowDefinition) =>
    definition.nodes.length > 0 && definition.attached?.start != null;
  const cursorOf = (run: StreamRun): string | null => run.cursor ?? null;
  const body = (run: StreamRun) => {
    const cursor = cursorOf(run);
    return cursor === null ? undefined : run.definition.nodes.find((n) => n.id === cursor)?.body;
  };
  const stageOf = (run: StreamRun) => {
    const cursor = cursorOf(run);
    return cursor === null ? undefined : run.definition.attached?.nodes[cursor]?.stage;
  };
  const startOf = (definition: WorkflowDefinition, stage: WorkflowStage) =>
    Object.entries(definition.attached?.nodes ?? {}).find(
      ([, node]) => node.stage === stage && node.startsStage,
    )?.[0];
  const stateRuleOf = (run: StreamRun, ruleId: string) =>
    run.definition.attached?.stateActions.find((rule) => rule.id === ruleId);

  function record(run: StreamRun, nodeId: string, status: StreamStepStatus, automatic: boolean) {
    const now = Date.now();
    run.steps.push({
      nodeId,
      visit: run.visit,
      status,
      automatic,
      sessionId: null,
      port: null,
      findings: [],
      detail: null,
      startedAt: now,
      finishedAt: status === "running" ? null : now,
    });
  }

  /** Arrives at a step. `wait` keeps it there for a person, as when they move to it. */
  function enter(run: StreamRun, node: string, wait = false) {
    run.cursor = node;
    run.activeStateAction = null;
    run.visit += 1;
    run.detail = null;
    run.personStarted = false;
    const kind = body(run)?.kind;
    if (wait) {
      run.state = "needs_you";
    } else if (kind === "end" && !run.held) {
      run.state = "finished";
      run.finishedAt = Date.now();
    } else if (!run.held && run.definition.attached?.nodes[node]?.automatic === true) {
      start(run, true);
    } else {
      run.state = "needs_you";
    }
  }

  function follow(run: StreamRun, port: string) {
    const cursor = cursorOf(run);
    const edge = run.definition.edges.find((e) => e.from === cursor && e.port === port);
    if (edge === undefined) throw new Error("That choice doesn't lead anywhere.");
    const last = run.steps.at(-1);
    if (last !== undefined) last.port = port;
    enter(run, edge.to);
  }

  function start(run: StreamRun, automatic: boolean) {
    const cursor = cursorOf(run);
    if (cursor === null) return;
    if (body(run)?.kind === "end") {
      run.state = "finished";
      run.finishedAt = Date.now();
      return;
    }
    run.state = "running";
    run.detail = null;
    run.personStarted = !automatic;
    record(run, cursor, "running", automatic);
    const { visit } = run;
    const check = body(run)?.kind === "check";
    const settle = () => {
      if (run.state !== "running" || run.visit !== visit) return;
      // The core settles a step from its session, so it runs while the agent works.
      if (!check && isWorking(run.streamId)) {
        setTimeout(settle, STEP_MILLIS);
        return;
      }
      const step = run.steps.at(-1);
      if (step !== undefined) {
        step.status = "succeeded";
        step.finishedAt = Date.now();
      }
      const current = body(run);
      if (current?.kind === "agent_task" && current.purpose === "local_review")
        reviewed.set(run.streamId, (reviewed.get(run.streamId) ?? 0) + 1);
      if (check) follow(run, (reviewed.get(run.streamId) ?? 0) % 2 === 1 ? "findings" : "clean");
      else follow(run, "next");
      if (run.switchTo !== null) replace(run, run.switchTo.definition);
      changed();
    };
    setTimeout(settle, check ? CHECK_MILLIS : STEP_MILLIS);
  }

  function startStateAction(run: StreamRun, rule: StateActionRule, automatic: boolean) {
    run.held = false;
    run.visit += 1;
    run.activeStateAction = rule.id;
    run.state = "running";
    run.detail = null;
    run.personStarted = !automatic;
    record(run, rule.id, "running", automatic);
    const { visit } = run;
    setTimeout(() => {
      if (run.state !== "running" || run.visit !== visit) return;
      const step = run.steps.at(-1);
      if (step !== undefined) {
        step.status = "succeeded";
        step.finishedAt = Date.now();
      }
      run.activeStateAction = null;
      if (rule.thenNode != null) {
        enter(run, rule.thenNode);
      } else {
        run.state = "needs_you";
      }
      if (run.switchTo !== null) replace(run, run.switchTo.definition);
      changed();
    }, STEP_MILLIS);
  }

  function create(streamId: string, definition: WorkflowDefinition, node: string | null) {
    const run: StreamRun = {
      id: crypto.randomUUID(),
      streamId,
      workflowId: definition.id,
      revision: savedOf(definition.id).approved?.revision ?? 1,
      definition,
      cursor: node,
      activeStateAction: null,
      stateActionFingerprints: {},
      visit: 0,
      state: "needs_you",
      detail: null,
      held: false,
      personStarted: false,
      origin: "default",
      agent: null,
      askedAboutClose: false,
      switchTo: null,
      steps: [],
      startedAt: Date.now(),
      finishedAt: null,
    };
    runs.set(streamId, run);
    if (node !== null) {
      enter(run, node);
    } else {
      run.visit = 1;
    }
  }

  function replace(run: StreamRun, definition: WorkflowDefinition) {
    const stage = stageOf(run);
    const node =
      (stage === undefined ? undefined : startOf(definition, stage)) ??
      (pullState(run.streamId) === "open" ? startOf(definition, "pull_request") : undefined) ??
      definition.attached?.start ??
      null;
    run.state = "replaced";
    create(run.streamId, definition, hasFlow(definition) ? node : null);
    // As in the core: a stop carries over to the new run.
    const fresh = runs.get(run.streamId);
    if (fresh !== undefined && run.held) {
      fresh.held = true;
      fresh.state = "needs_you";
      fresh.detail = "Stopped. Nothing else starts until you continue.";
    }
  }

  /** Moves a run to where its pull request is, as the core does. */
  function followPull(run: StreamRun) {
    if (run.state === "finished" || run.state === "replaced") return;
    const pull = pullState(run.streamId);
    const cursor = cursorOf(run);
    const place = cursor === null ? undefined : run.definition.attached?.nodes[cursor];
    if (pull === "merged") {
      if (hasFlow(run.definition) && body(run)?.kind !== "end") {
        const done =
          startOf(run.definition, "done") ??
          run.definition.nodes.find((node) => node.body.kind === "end")?.id;
        if (done !== undefined) {
          run.cursor = done;
          run.visit += 1;
        }
      }
      run.state = "finished";
      run.detail = "The pull request merged.";
    } else if (
      hasFlow(run.definition) &&
      pull === "open" &&
      run.state !== "running" &&
      ((place?.stage !== "pull_request" && place?.stage !== "done") ||
        (run.state === "needs_you" && place.whileChanged && !isRevising(run.streamId)))
    ) {
      const response = startOf(run.definition, "pull_request");
      if (response !== undefined) enter(run, response);
    }
  }

  function current(runId: string): StreamRun {
    const run = [...runs.values()].find((candidate) => candidate.id === runId);
    if (run === undefined) throw new Error("This workflow has already ended.");
    return run;
  }

  /** The first step on each path from the cursor that waits for a person. */
  function stopsAfter(run: StreamRun): string[] {
    const cursor = cursorOf(run);
    if (cursor === null) return [];
    const labels = new Set<string>();
    const seen = new Set<string>();
    const queue = run.definition.edges.filter((e) => e.from === cursor).map((e) => e.to);
    for (let id = queue.shift(); id !== undefined; id = queue.shift()) {
      const at = id;
      const node = run.definition.nodes.find((n) => n.id === at);
      if (node === undefined) continue;
      if (waits(run.definition, at, node.body)) labels.add(node.label);
      else if (!seen.has(at)) {
        seen.add(at);
        queue.push(...run.definition.edges.filter((e) => e.from === at).map((e) => e.to));
      }
    }
    return [...labels];
  }

  const waits = (definition: WorkflowDefinition, id: string, node: NodeBody) =>
    node.kind !== "end" && definition.attached?.nodes[id]?.automatic === false;

  const stopsOf = (definition: WorkflowDefinition) => [
    ...new Set(
      definition.nodes
        .filter((node) => waits(definition, node.id, node.body))
        .map((node) => node.label),
    ),
  ];

  const isActiveRun = (run: StreamRun) => run.state !== "finished" && run.state !== "replaced";

  function addDraft(definition: WorkflowDefinition): Workflow {
    const saved = save(definition, false);
    WORKFLOWS.push(saved);
    return structuredClone(saved.workflow);
  }

  function buildActions(
    run: StreamRun | null,
    streamId: string,
    defaultAgent: SessionProvider,
    activeRules: readonly RuleId[],
    interruptActions: readonly StreamWorkflowAction[],
    hasContext: boolean,
    issue: { openDelivery: string | null } | null,
  ): StreamWorkflowAction[] {
    const actions: StreamWorkflowAction[] = [...interruptActions];
    if (run === null || !isActiveRun(run)) {
      const firstAvailable = actions.find((item) => item.unavailable === null);
      if (firstAvailable !== undefined) firstAvailable.primary = true;
      return actions;
    }
    if (run.state === "running" || run.state === "ready") {
      actions.push({
        id: `interrupt:stop:${run.id}`,
        label: "Stop",
        source: { kind: "interrupt" },
        action: runCta("Stop", { type: "stop_stream_run", runId: run.id }),
        primary: false,
        unavailable: null,
        provider: null,
        caution: null,
      });
      // As in the core (attached_view.rs): Take over switches to Manual, and
      // neither interrupt is the main action.
      if (run.workflowId !== MANUAL && run.switchTo === null)
        actions.push({
          id: `interrupt:take_over:${run.id}`,
          label: "Take over",
          source: { kind: "interrupt" },
          action: runCta("Take over", {
            type: "attach_workflow",
            streamId: run.streamId,
            workflowId: MANUAL,
          }),
          primary: false,
          unavailable: null,
          provider: null,
          caution: null,
        });
      return actions;
    }

    // As in the core: an Issue stays at Planning wherever its run is. It
    // builds in a Delivery sub-stream (Build it now), or opens the one
    // already under way (Open build).
    if (issue !== null) {
      if (!hasContext) return actions;
      const nodeId = cursorOf(run) ?? "planning";
      const source = { kind: "flow_step" as const, nodeId };
      actions.push(
        issue.openDelivery !== null
          ? {
              id: `flow:${nodeId}:open_build`,
              label: "Open build",
              source,
              action: { kind: "open_stream", name: "Open build", streamId: issue.openDelivery },
              primary: true,
              unavailable: null,
              provider: null,
              caution: null,
            }
          : {
              id: `flow:${nodeId}:build`,
              label: "Build it now",
              source,
              action: runCta("Build it now", {
                type: "start_delivery",
                streamId,
                provider: defaultAgent,
                model: null,
                effort: null,
              }),
              primary: true,
              unavailable: null,
              provider: defaultAgent,
              caution: null,
            },
      );
      return actions;
    }

    const cursor = cursorOf(run);
    const currentNode =
      cursor === null ? undefined : run.definition.nodes.find((n) => n.id === cursor);
    const choose = (choice: StreamRunChoice): Action => ({
      type: "continue_stream_run",
      runId: run.id,
      visit: run.visit,
      choice,
    });

    if (currentNode !== undefined) {
      const source = { kind: "flow_step" as const, nodeId: currentNode.id };
      switch (currentNode.body.kind) {
        case "planning": {
          if (!hasContext) break;
          actions.push({
            id: `flow:${currentNode.id}:build`,
            label: "Build it",
            source,
            action: runCta("Build it", {
              type: "start_stream_work",
              streamId,
              provider: defaultAgent,
              rows: 0,
              cols: 0,
              model: null,
              effort: null,
            }),
            primary: false,
            unavailable: null,
            provider: defaultAgent,
            caution: null,
          });
          break;
        }
        case "your_turn": {
          if (!hasGithubRemote(streamId)) break;
          if (currentNode.body.task === "open_pull_request") {
            actions.push({
              id: `flow:${currentNode.id}:open_pr`,
              label: "Create PR",
              source,
              action: { kind: "prepare_pull_request" },
              primary: false,
              unavailable: null,
              provider: null,
              caution: null,
            });
          } else if (currentNode.body.task === "update_pull_request") {
            actions.push({
              id: `flow:${currentNode.id}:update_pr`,
              label: "Update PR",
              source,
              action: { kind: "prepare_pull_request" },
              primary: false,
              unavailable: null,
              provider: null,
              caution: null,
            });
          }
          break;
        }
        case "agent_task": {
          actions.push({
            id: `flow:${currentNode.id}:start`,
            label: `Start ${currentNode.label}`,
            source,
            action: runCta(`Start ${currentNode.label}`, choose({ kind: "start", agent: null })),
            primary: false,
            unavailable: null,
            provider: currentNode.body.provider ?? defaultAgent,
            caution: null,
          });
          if (
            run.definition.edges.some(
              (edge) => edge.from === currentNode.id && edge.port === "next",
            )
          ) {
            actions.push({
              id: `flow:${currentNode.id}:skip`,
              label: `Skip ${currentNode.label}`,
              source,
              action: runCta(
                `Skip ${currentNode.label}`,
                choose({ kind: "follow", port: "next", agent: null }),
              ),
              primary: false,
              unavailable: null,
              provider: null,
              caution: null,
            });
          }
          break;
        }
        case "check":
        case "direct_action": {
          actions.push({
            id: `flow:${currentNode.id}:start`,
            label: `Run ${midSentence(currentNode.label)}`,
            source,
            action: runCta(
              `Run ${midSentence(currentNode.label)}`,
              choose({ kind: "start", agent: null }),
            ),
            primary: false,
            unavailable: null,
            provider: null,
            caution: null,
          });
          break;
        }
        case "end":
        case "trigger":
        case "wait":
        case "branch":
        case "human_review":
          break;
      }
    }

    const activeSet = new Set(activeRules);
    for (const rule of run.definition.attached?.stateActions ?? []) {
      if (!activeSet.has(rule.state)) continue;
      const provider =
        rule.node.body.kind === "agent_task" ? (rule.node.body.provider ?? defaultAgent) : null;
      actions.push({
        id: `state:${rule.id}`,
        label: rule.node.label,
        source: {
          kind: "state_action",
          ruleId: rule.id,
          state: rule.state,
          stateLabel: stateActionLabel(rule.state),
          automatic: rule.automatic,
        },
        action: runCta(
          rule.node.label,
          choose({ kind: "start_state_action", ruleId: rule.id, agent: null, commentIds: [] }),
        ),
        primary: false,
        unavailable: null,
        provider,
        caution: null,
      });
    }

    const firstAvailable = actions.find(
      (item) =>
        item.unavailable === null &&
        !(
          item.source.kind === "state_action" && item.source.state === "pr_branch_update_available"
        ),
    );
    if (firstAvailable !== undefined) firstAvailable.primary = true;
    return actions;
  }

  return {
    /** As the core does after a local merge: finished, as after a merged pull request. */
    mergedLocally(streamId: string) {
      const run = runs.get(streamId);
      if (run === undefined || !isActiveRun(run)) return;
      const done = run.definition.nodes.find((node) => node.body.kind === "end")?.id;
      if (done !== undefined) {
        run.cursor = done;
        run.visit += 1;
      }
      run.state = "finished";
      run.detail = "It was merged into the main branch.";
      changed();
    },
    has: (id: string) => WORKFLOWS.some(({ workflow }) => workflow.definition.id === id),
    get: (id: string): WorkflowView => ({
      workflow: structuredClone(savedOf(id).workflow),
      problems: validate(savedOf(id).workflow.definition),
      runs: [],
      nextDueAt: null,
      health: { lastPassAt: null, lastError: null, queued: 0 },
      attentionCount: 0,
      memory: [],
    }),
    create(): Workflow {
      return addDraft({
        id: crypto.randomUUID(),
        name: "Untitled workflow",
        repositoryIds: [],
        target: { kind: "trigger_stream" },
        failurePolicy: "keep_enabled",
        memoryEnabled: false,
        requiresReview: false,
        attached: {
          start: "planning",
          nodes: {
            planning: {
              stage: "planning",
              startsStage: true,
              automatic: false,
              whileChanged: false,
              timeLimitMinutes: null,
            },
          },
          loops: {},
          stateActions: [],
        },
        nodes: [{ id: "planning", label: "Planning", body: { kind: "planning" } }],
        edges: [],
      });
    },
    copy(id: string): Workflow {
      const definition = structuredClone(savedOf(id).workflow.definition);
      definition.id = crypto.randomUUID();
      definition.name += " copy";
      return addDraft(definition);
    },
    importDraft(definition: WorkflowDefinition): Workflow {
      return addDraft(structuredClone(definition));
    },
    edit(definition: WorkflowDefinition, expectedRevision: number): Workflow {
      const saved = savedOf(definition.id);
      const { workflow } = saved;
      if (workflow.revision !== expectedRevision)
        throw new Error("This workflow changed in another editor. Reopen it before saving.");
      if (workflow.state === "enabled") {
        const [problem] = validate(definition);
        if (problem) throw new Error(problem.message);
      }
      workflow.definition = structuredClone(definition);
      workflow.revision += 1;
      workflow.updatedAt = Date.now();
      if (workflow.state === "enabled") {
        saved.approved = {
          revision: workflow.revision,
          definition: structuredClone(workflow.definition),
        };
      }
      return structuredClone(workflow);
    },
    approve(id: string, revision: number): Workflow {
      const saved = savedOf(id);
      if (saved.workflow.revision !== revision)
        throw new Error("This workflow changed since you opened it.");
      const [problem] = validate(saved.workflow.definition);
      if (problem) throw new Error(problem.message);
      saved.workflow.state = "enabled";
      saved.approved = { revision, definition: structuredClone(saved.workflow.definition) };
      return structuredClone(saved.workflow);
    },
    archive(
      id: string,
      repositoryIds: string[],
      handoffFrom: (workflowId: string) => string[],
    ): Workflow {
      const saved = savedOf(id);
      if (saved.workflow.state === "archived") return structuredClone(saved.workflow);
      const defaultRepos = repositoryIds.filter(
        (repoId) => defaultFor(repoId) === id || defaultReviewFor(repoId) === id,
      );
      if (defaultRepos.length > 0)
        throw new Error(
          `Change the default workflow for ${defaultRepos.join(", ")} before archiving this workflow.`,
        );
      const active = [...runs.values()].filter(
        (run) => run.workflowId === id && isActiveRun(run),
      ).length;
      if (active > 0)
        throw new Error(
          active === 1
            ? "Switch or finish 1 active stream using this workflow before archiving it."
            : `Switch or finish ${String(active)} active streams using this workflow before archiving it.`,
        );
      const sources = handoffFrom(id);
      if (sources.length > 0)
        throw new Error(
          `Change the handoff in ${sources.join(", ")} before archiving this workflow.`,
        );
      saved.workflow.state = "archived";
      saved.workflow.updatedAt = Date.now();
      return structuredClone(saved.workflow);
    },
    /** What the Automate page shows. */
    list(
      repositoryIds: string[],
      handoffFrom: (workflowId: string) => string[],
    ): AttachedWorkflowSummary[] {
      return WORKFLOWS.filter(({ workflow }) => workflow.state !== "archived").map(
        ({ workflow: { definition, revision }, approved }) => ({
          definition: structuredClone(definition),
          revision,
          approvedRevision: approved?.revision ?? null,
          shipped:
            definition.id === MANUAL || definition.id === SEMI || definition.id === TEAMMATE_PR,
          stops: stopsOf(definition),
          stateActionCount: definition.attached?.stateActions.length ?? 0,
          handoffSteps:
            approved === null
              ? []
              : approved.definition.nodes
                  .filter((node) => node.body.kind !== "end" && node.body.kind !== "check")
                  .map((node) => ({ id: node.id, label: node.label })),
          activeStreams: [...runs.values()].filter(
            (run) => run.workflowId === definition.id && isActiveRun(run),
          ).length,
          defaultFor: repositoryIds.filter((id) => defaultFor(id) === definition.id),
          reviewDefaultFor: repositoryIds.filter((id) => defaultReviewFor(id) === definition.id),
          handoffFrom: handoffFrom(definition.id),
          availableFor:
            approved === null
              ? []
              : repositoryIds.filter((id) => matchesRepository(approved.definition, id)),
        }),
      );
    },
    actionsForRule(streamId: string, rule: RuleId): CallToAction[] {
      const run = runs.get(streamId);
      if (run === undefined || !isActiveRun(run) || run.state !== "needs_you") return [];
      const matching = (run.definition.attached?.stateActions ?? []).filter(
        (item) => item.state === rule,
      );
      return matching.map((item) =>
        runCta(item.node.label, {
          type: "continue_stream_run",
          runId: run.id,
          visit: run.visit,
          choice: { kind: "start_state_action", ruleId: item.id, agent: null, commentIds: [] },
        }),
      );
    },
    view(
      streamId: string,
      repositoryId: string | null,
      defaultAgent: SessionProvider = "codex",
      activeRules: readonly RuleId[] = [],
      interruptActions: readonly StreamWorkflowAction[] = [],
      hasContext = true,
      issue = false,
      openDelivery: string | null = null,
    ): AttachedWorkflowView {
      const run = runs.get(streamId) ?? null;
      if (run !== null) followPull(run);
      const active = run !== null && isActiveRun(run);
      const shown = run !== null && (active || run.state === "finished");
      const currentBody = active ? body(run) : undefined;
      const activeRule =
        active && run.activeStateAction != null
          ? stateRuleOf(run, run.activeStateAction)
          : undefined;
      const nowLabel = activeRule
        ? activeRule.node.label
        : shown && cursorOf(run) !== null
          ? (run.definition.nodes.find((node) => node.id === run.cursor)?.label ?? null)
          : null;
      return {
        run: run === null ? null : structuredClone(run),
        now: nowLabel,
        buildAction:
          active && !issue && currentBody?.kind === "planning"
            ? {
                type: "start_stream_work",
                streamId,
                provider: defaultAgent,
                rows: 0,
                cols: 0,
                model: null,
                effort: null,
              }
            : null,
        reviewSuggestion: null,
        stopsNext: active ? stopsAfter(run) : [],
        choices: WORKFLOWS.flatMap(({ workflow, approved }) =>
          workflow.state === "archived" || approved === null ? [] : [approved.definition],
        )
          .filter((definition) => matchesRepository(definition, repositoryId))
          .map((definition) => ({
            workflowId: definition.id,
            name: definition.name,
            stops: stopsOf(definition),
            unavailable: null,
          })),
        newerVersion: active && (savedOf(run.workflowId).approved?.revision ?? 0) > run.revision,
        defaultWorkflow: defaultFor(repositoryId),
        defaultReviewWorkflow: defaultReviewFor(repositoryId),
        manualWorkflow: MANUAL,
        actions: buildActions(
          run,
          streamId,
          defaultAgent,
          activeRules,
          interruptActions,
          hasContext,
          issue ? { openDelivery } : null,
        ),
      };
    },
    created(streamId: string, repositoryId: string | null) {
      if (repositoryId === null) return;
      const definition = definitionOf(defaultFor(repositoryId));
      create(
        streamId,
        definition,
        hasFlow(definition) ? (definition.attached?.start ?? null) : null,
      );
    },
    /** As in the core: before any work, the new repository's default replaces the old one's. */
    moved(streamId: string, to: string | null) {
      const run = runs.get(streamId);
      if (run === undefined || !isActiveRun(run)) {
        if (to !== null) this.created(streamId, to);
        return;
      }
      const untouched =
        run.state !== "running" &&
        run.steps.length === 0 &&
        (run.planningSessionId ?? null) === null &&
        run.switchTo === null;
      const replaceable = run.origin === "default" || !matchesRepository(run.definition, to);
      if (!untouched || !replaceable) return;
      if (to === null) {
        if (run.held) return;
        run.state = "replaced";
        run.detail = "Moved out of its repository.";
        run.switchTo = null;
        run.switchToNode = null;
        run.finishedAt = Date.now();
        return;
      }
      const next = defaultFor(to);
      if (run.workflowId !== next) replace(run, definitionOf(next));
    },
    attachForPullRequest(streamId: string, repositoryId: string | null, isTeammate: boolean) {
      if (repositoryId === null) return;
      const existing = runs.get(streamId);
      const isUntouchedPlanning =
        existing !== undefined &&
        isActiveRun(existing) &&
        existing.steps.length === 0 &&
        body(existing)?.kind === "planning";
      if (existing !== undefined && isActiveRun(existing) && !(isTeammate && isUntouchedPlanning)) {
        return;
      }
      if (existing !== undefined && isActiveRun(existing)) {
        existing.state = "replaced";
      }
      const id = isTeammate ? defaultReviewFor(repositoryId) : defaultFor(repositoryId);
      const definition = definitionOf(id);
      const startNode = hasFlow(definition)
        ? (startOf(definition, "pull_request") ?? definition.attached?.start ?? null)
        : null;
      create(streamId, definition, startNode);
    },
    attach(streamId: string, workflowId: string): StreamRun {
      const definition = definitionOf(workflowId);
      const run = runs.get(streamId);
      if (run === undefined || run.state === "finished") {
        const startNode = hasFlow(definition)
          ? pullState(streamId) === "open"
            ? (startOf(definition, "pull_request") ?? definition.attached?.start ?? null)
            : (definition.attached?.start ?? null)
          : null;
        create(streamId, definition, startNode);
      } else if (run.state === "running" && !SWITCH_AT_ONCE) {
        run.switchTo = { revision: 1, definition };
      } else {
        replace(run, definition);
      }
      const next = runs.get(streamId);
      if (next === undefined) throw new Error("This workflow can't be attached.");
      if (next.workflowId === workflowId && next.switchTo === null) next.origin = "person";
      return structuredClone(next);
    },
    /** Starts a stream's workflow over from its first step (the website's workflow scene). */
    restart(streamId: string, workflowId: string) {
      const run = runs.get(streamId);
      if (run !== undefined) run.state = "replaced";
      const definition = definitionOf(workflowId);
      create(streamId, definition, definition.attached?.start ?? null);
      changed();
    },
    /** Build it, as the workflow's build step. False if it isn't planning. */
    build(streamId: string): boolean {
      const run = runs.get(streamId);
      if (run === undefined || body(run)?.kind !== "planning") return false;
      run.held = false;
      const cursor = cursorOf(run);
      if (cursor !== null) record(run, cursor, "succeeded", false);
      // Held while it moves, so the person's click is what starts it.
      run.held = true;
      follow(run, "build");
      run.held = false;
      start(run, false);
      return true;
    },
    continue(runId: string, visit: number, choice: StreamRunChoice): StreamRun {
      const run = current(runId);
      if (run.visit !== visit || run.state !== "needs_you")
        throw new Error("This workflow has moved on. Check where it is, then try again.");
      const pull = pullState(run.streamId);
      if (pull === "merged") throw new Error("The pull request merged.");
      if (pull === "closed")
        throw new Error("This stream's pull request is closed. Reopen it to continue.");
      if (choice.kind === "start") {
        run.held = false;
        run.visit += 1;
        start(run, false);
      } else if (choice.kind === "start_state_action") {
        const rule = stateRuleOf(run, choice.ruleId);
        if (rule === undefined) throw new Error("That state action is no longer in this workflow.");
        startStateAction(run, rule, false);
      } else if (choice.kind === "move") {
        const node = run.definition.nodes.find(
          ({ id }) => id === choice.nodeId && id !== run.cursor,
        );
        if (node === undefined) throw new Error("Choose a different step in this workflow.");
        const shouldStart = choice.start || choice.agent !== null;
        if (shouldStart && node.body.kind !== "agent_task")
          throw new Error("This step isn't an agent task.");
        const place = run.definition.attached?.nodes[node.id];
        if (
          pull === "open" &&
          ((place?.stage !== "pull_request" && place?.stage !== "done") ||
            (!shouldStart && place.whileChanged && !isRevising(run.streamId)))
        )
          throw new Error("That step isn't available at the pull request's current stage.");
        run.held = false;
        enter(run, node.id, true);
        if (shouldStart) start(run, false);
      } else {
        run.held = false;
        const kind = body(run)?.kind;
        const cursor = cursorOf(run);
        if (cursor !== null)
          record(run, cursor, kind === "agent_task" ? "skipped" : "succeeded", false);
        follow(run, choice.port);
      }
      return structuredClone(run);
    },
    stop(runId: string): StreamRun {
      const run = current(runId);
      const step = run.steps.at(-1);
      if (step?.status === "running") {
        step.status = "interrupted";
        step.finishedAt = Date.now();
      }
      run.activeStateAction = null;
      run.held = true;
      run.state = "needs_you";
      run.detail = "Stopped. Nothing else starts until you continue.";
      return structuredClone(run);
    },
    setDefault(
      repositoryId: string,
      workflowId: string,
      kind: RepositoryWorkflowKind = "own_streams",
    ) {
      if (!matchesRepository(definitionOf(workflowId), repositoryId)) {
        throw new Error("Turn this workflow on for this repository before making it the default.");
      }
      if (kind === "teammate_pull_requests") {
        reviewDefaults.set(repositoryId, workflowId);
      } else {
        defaults.set(repositoryId, workflowId);
      }
    },
    /** What the sidebar shows, as readiness does in the core. */
    activity(streamId: string): { busy: boolean; step: string; text: string } | null {
      const run = runs.get(streamId);
      if (run === undefined) return null;
      const activeRule =
        run.activeStateAction != null ? stateRuleOf(run, run.activeStateAction) : undefined;
      const label =
        activeRule?.node.label ??
        run.definition.nodes.find((node) => node.id === run.cursor)?.label ??
        "";
      if (run.state === "running" || run.state === "ready")
        return { busy: true, step: label, text: `Workflow: ${label}` };
      if (run.state === "needs_you" && run.detail !== null)
        return { busy: false, step: label, text: run.detail };
      return null;
    },
  };
}
