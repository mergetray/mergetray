import { repositoryLabel } from "../lib/repository";
/**
 * Triggers for the browser preview. Loosely follows the core: triggers
 * created with their first source, sources of three kinds with secrets the
 * interface never sees again, the variables GitHub sources provide, and a
 * few recorded deliveries. Nothing listens on a port or polls GitHub here.
 */
import { conditionsOf } from "../lib/triggerConditions";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { FailWith } from "./backend";
import type { GithubWatch } from "../bindings/GithubWatch";
import type { PollStatus } from "../bindings/PollStatus";
import type { Repository } from "../bindings/Repository";
import type { SourceDefinition } from "../bindings/SourceDefinition";
import type { SourceSummary } from "../bindings/SourceSummary";
import type { Trigger } from "../bindings/Trigger";
import type { TriggerDefinition } from "../bindings/TriggerDefinition";
import type { TriggerDelivery } from "../bindings/TriggerDelivery";
import type { TriggerSource } from "../bindings/TriggerSource";
import type { TriggerSourceInput } from "../bindings/TriggerSourceInput";
import type { TaskParameter } from "../bindings/TaskParameter";
import type { TriggerSummary } from "../bindings/TriggerSummary";
import type { TriggerVariable } from "../bindings/TriggerVariable";

interface TriggerHost {
  fail: FailWith;
  /** Registered repositories, which GitHub sources read. */
  repositories: () => Repository[];
  /** Names of workflows, not archived, that run on a trigger. */
  workflowsUsing: (triggerId: string) => string[];
}

type TriggerAction = Extract<
  Action,
  {
    type:
      | "create_trigger"
      | "edit_trigger"
      | "delete_trigger"
      | "save_trigger_source"
      | "enable_trigger_source"
      | "pause_trigger_source"
      | "delete_trigger_source";
  }
>;

const PORT = 52710;
const CLOCK_ALLOWANCE = 60_000;
/** The parameters every task template may use (`tasks.rs`). */
export const TASK_PARAMETERS: readonly TaskParameter[] = [
  "pr_number",
  "pr_url",
  "pr_title",
  "head_branch",
  "base_branch",
  "stream_title",
  "stream_intent",
];

// Mirrors `sources::github::variables` in the core.
const GITHUB_FIELDS: Record<GithubWatch["kind"], [string, string][]> = {
  issue_labeled: [
    ["issue_title", "issue.title"],
    ["issue_number", "issue.number"],
    ["issue_url", "issue.html_url"],
    ["issue_body", "issue.body"],
    ["issue_author", "issue.user.login"],
    ["label", "label.name"],
  ],
  deployment_status: [
    ["environment", "deployment.environment"],
    ["deployment_ref", "deployment.ref"],
    ["deployment_sha", "deployment.sha"],
    ["deployment_state", "deployment_status.state"],
    ["deployment_description", "deployment_status.description"],
    ["environment_url", "deployment_status.environment_url"],
  ],
  workflow_run: [
    ["workflow", "workflow_run.name"],
    ["run_conclusion", "workflow_run.conclusion"],
    ["run_url", "workflow_run.html_url"],
    ["run_branch", "workflow_run.head_branch"],
    ["run_sha", "workflow_run.head_sha"],
    ["run_number", "workflow_run.run_number"],
  ],
  release_published: [
    ["release_name", "release.name"],
    ["release_tag", "release.tag_name"],
    ["release_url", "release.html_url"],
    ["release_notes", "release.body"],
  ],
};

function provided(definition: SourceDefinition): TriggerVariable[] {
  if (definition.kind !== "github") return [];
  const fields: [string, string][] = [
    ...GITHUB_FIELDS[definition.watch.kind],
    ["repository", "repository.full_name"],
  ];
  return fields.map(([name, path]) => ({ name, path }));
}

function watchPhrase(watch: GithubWatch): string {
  switch (watch.kind) {
    case "issue_labeled":
      return `issues labeled ${watch.label}`;
    case "deployment_status":
      return `deployment statuses in ${watch.environment}`;
    case "workflow_run":
      return watch.conclusion === null
        ? `${watch.workflow} runs`
        : `${watch.workflow} runs that end in ${watch.conclusion.replace("_", " ")}`;
    case "release_published":
      return "published releases";
  }
}

export function mockTriggers(host: TriggerHost) {
  const triggers: Trigger[] = [];
  const sources: TriggerSource[] = [];
  const deliveries = new Map<string, TriggerDelivery[]>();

  const require = (id: string): Trigger =>
    triggers.find((trigger) => trigger.id === id) ??
    host.fail({ kind: "not_found", message: `Trigger ${id} does not exist` });

  const requireSource = (id: string): TriggerSource =>
    sources.find((source) => source.id === id) ??
    host.fail({ kind: "not_found", message: `Source ${id} does not exist` });

  const sourcesOf = (triggerId: string) =>
    sources.filter((source) => source.triggerId === triggerId);

  const field = (value: string, what: string): string => {
    if (value.trim() === "") host.fail({ kind: "invalid", message: `${what} is required.` });
    return value.trim();
  };

  const variables = (definition: TriggerDefinition, kinds: SourceDefinition[]) => {
    const all: TriggerVariable[] = definition.bindings.map(({ path, variable }) => ({
      name: variable,
      path,
    }));
    const bound = new Set(all.map((variable) => variable.name));
    for (const kind of kinds) {
      for (const variable of provided(kind)) {
        if (bound.has(variable.name))
          host.fail({
            kind: "invalid",
            message: `{{${variable.name}}} comes from the GitHub source already. Remove the binding, or name it differently.`,
          });
      }
    }
    // Mirrors the core: only what every source provides, since a delivery
    // fills in only its own source's.
    const [first, ...rest] = kinds;
    if (first === undefined) return all;
    return [
      ...all,
      ...provided(first).filter((variable) =>
        rest.every((other) => provided(other).some(({ name }) => name === variable.name)),
      ),
    ];
  };

  const describe = (definition: SourceDefinition): string => {
    switch (definition.kind) {
      case "github": {
        const repository = host
          .repositories()
          .find((repository) => repository.id === definition.repositoryId);
        const name =
          repository === undefined ? "a removed repository" : repositoryLabel(repository);
        return `GitHub ${name}: ${watchPhrase(definition.watch)}`;
      }
      case "http":
        return "Webhook";
      case "link":
        return "Link or command";
    }
  };

  const validate = (definition: TriggerDefinition): TriggerDefinition => {
    const seen = new Set<string>();
    const bindings = definition.bindings.map((binding) => {
      const variable = binding.variable.trim();
      if (!/^[a-z][a-z0-9_]{0,39}$/.test(variable))
        host.fail({
          kind: "invalid",
          message: `Variable names use lowercase letters, digits, and underscores, starting with a letter: ${variable}.`,
        });
      if (TASK_PARAMETERS.some((parameter) => parameter === variable))
        host.fail({
          kind: "invalid",
          message: `${variable} is a task parameter. Choose another variable name.`,
        });
      if (seen.has(variable))
        host.fail({ kind: "invalid", message: `Bind ${variable} only once.` });
      seen.add(variable);
      return { variable, path: field(binding.path, "Each binding's path") };
    });
    return {
      name: field(definition.name, "A name"),
      matchRule:
        definition.matchRule === null
          ? null
          : "all" in definition.matchRule
            ? {
                all: definition.matchRule.all.map((condition) =>
                  condition.kind === "equals"
                    ? {
                        ...condition,
                        path: field(condition.path, "The match path"),
                        equals: field(condition.equals, "The match value"),
                      }
                    : {
                        ...condition,
                        path: field(condition.path, "The current collection path"),
                        previousPath: field(condition.previousPath, "The previous collection path"),
                        value: field(condition.value, "The added value"),
                      },
                ),
              }
            : {
                path: field(definition.matchRule.path, "The match path"),
                equals: field(definition.matchRule.equals, "The match value"),
              },
      bindings,
    };
  };

  const validateSource = (definition: SourceDefinition): SourceDefinition => {
    switch (definition.kind) {
      case "github": {
        if (!host.repositories().some((repository) => repository.id === definition.repositoryId))
          host.fail({ kind: "invalid", message: "Choose a registered repository." });
        const { watch } = definition;
        const checked = ((): GithubWatch => {
          switch (watch.kind) {
            case "issue_labeled":
              return { kind: watch.kind, label: field(watch.label, "The label") };
            case "deployment_status":
              return {
                kind: watch.kind,
                environment: field(watch.environment, "The environment"),
              };
            case "workflow_run":
              return {
                kind: watch.kind,
                workflow: field(watch.workflow, "The workflow"),
                conclusion: watch.conclusion,
              };
            case "release_published":
              return watch;
          }
        })();
        return { ...definition, watch: checked };
      }
      case "http":
        return {
          kind: "http",
          auth:
            definition.auth.kind === "hmac"
              ? { kind: "hmac", header: field(definition.auth.header, "The signature header") }
              : definition.auth,
          deliveryId:
            definition.deliveryId.kind === "header"
              ? {
                  kind: "header",
                  name: field(definition.deliveryId.name, "The delivery ID header"),
                }
              : definition.deliveryId.kind === "body_path"
                ? {
                    kind: "body_path",
                    path: field(definition.deliveryId.path, "The delivery ID path"),
                  }
                : definition.deliveryId,
        };
      case "link":
        return definition;
    }
  };

  const secretOf = (input: TriggerSourceInput): string | null => {
    const secret = input.secret?.trim() ?? "";
    if (secret === "") return null;
    if (input.definition.kind === "github")
      host.fail({ kind: "invalid", message: "GitHub sources take no secret." });
    if (secret.length < 16 || secret.length > 500)
      host.fail({ kind: "invalid", message: "The secret needs 16 to 500 characters." });
    return secret;
  };

  const starting = (cursor: number | null, at: number): PollStatus => ({
    cursor,
    lastPolledAt: null,
    lastDelivered: 0,
    lastError: null,
    failures: 0,
    nextPollAt: at,
  });

  const check = (trigger: Trigger, replacing: string | null, definition: SourceDefinition) => {
    const others = sourcesOf(trigger.id).filter((source) => source.id !== replacing);
    if (definition.kind === "link" && others.some((other) => other.definition.kind === "link"))
      host.fail({ kind: "invalid", message: "This trigger already has a link or command source." });
    variables(trigger.definition, [...others.map((other) => other.definition), definition]);
  };

  const addSource = (trigger: Trigger, input: TriggerSourceInput, at: number): TriggerSource => {
    const definition = validateSource(input.definition);
    const secret = secretOf(input);
    if (definition.kind !== "github" && secret === null)
      host.fail({ kind: "invalid", message: "A new source needs a secret. Generate one." });
    check(trigger, null, definition);
    const source: TriggerSource = {
      id: crypto.randomUUID(),
      triggerId: trigger.id,
      definition,
      enabled: true,
      poll:
        definition.kind === "github"
          ? starting(input.includeExisting ? null : at - CLOCK_ALLOWANCE, at)
          : null,
      createdAt: at,
      updatedAt: at,
    };
    sources.push(source);
    return source;
  };

  // Mirrors `links::hook_link` and `links::hook_command` in the core.
  const localTriggers = (trigger: Trigger) => {
    const [rule, second] = conditionsOf(trigger.definition.matchRule);
    const field =
      rule !== undefined &&
      second === undefined &&
      rule.kind === "equals" &&
      /^[\w-]+$/.test(rule.path)
        ? rule
        : null;
    const pair = field === null ? null : `${field.path}=${field.equals}`;
    const query =
      field === null ? "" : `&${new URLSearchParams([[field.path, field.equals]]).toString()}`;
    const argument =
      pair === null
        ? ""
        : /^[\w./:=@%+,-]+$/.test(pair)
          ? ` ${pair}`
          : ` '${pair.replaceAll("'", "'\\''")}'`;
    return {
      link: `mergetray://hook/${trigger.id}?token=SECRET${query}`,
      command: `/Applications/MergeTray.app/Contents/MacOS/mergetray hook ${trigger.id} --token SECRET${argument}`,
    };
  };

  const summarize = (trigger: Trigger, source: TriggerSource): SourceSummary => ({
    source: structuredClone(source),
    description: describe(source.definition),
    url:
      source.definition.kind === "http"
        ? `http://127.0.0.1:${String(PORT)}/hooks/${source.id}`
        : null,
    ...(source.definition.kind === "link" ? localTriggers(trigger) : { link: null, command: null }),
    variables: provided(source.definition),
  });

  return {
    /** The trigger's variable names, or `null` when it doesn't exist. */
    variableNames: (id: string): string[] | null => {
      const trigger = triggers.find((trigger) => trigger.id === id);
      if (trigger === undefined) return null;
      return variables(
        trigger.definition,
        sourcesOf(id).map((source) => source.definition),
      ).map((variable) => variable.name);
    },

    list(): TriggerSummary[] {
      return triggers.map((trigger) => ({
        trigger: structuredClone(trigger),
        sources: sourcesOf(trigger.id).map((source) => summarize(trigger, source)),
        variables: variables(
          trigger.definition,
          sourcesOf(trigger.id).map((source) => source.definition),
        ),
        workflows: host.workflowsUsing(trigger.id),
      }));
    },

    /** Pretends a source polled, for the preview's sample data. */
    simulatePoll(id: string, at: number, delivered: number, error: string | null) {
      const source = requireSource(id);
      if (source.poll === null) return;
      source.poll = {
        ...source.poll,
        lastPolledAt: at,
        lastDelivered: error === null ? delivered : 0,
        lastError: error,
        failures: error === null ? 0 : source.poll.failures + 1,
        nextPollAt: at + (error === null ? 60_000 : 120_000),
      };
    },

    /** Records sample deliveries for the preview. */
    seedDeliveries(triggerId: string, recorded: TriggerDelivery[]) {
      deliveries.set(triggerId, recorded);
    },

    deliveries(id: string, limit: number): TriggerDelivery[] {
      require(id);
      return structuredClone((deliveries.get(id) ?? []).slice(0, limit));
    },

    handle(action: TriggerAction, at: number): ActionOutcome {
      switch (action.type) {
        case "create_trigger": {
          const trigger: Trigger = {
            id: crypto.randomUUID(),
            definition: validate(action.definition),
            createdAt: at,
            updatedAt: at,
          };
          triggers.push(trigger);
          try {
            addSource(trigger, action.source, at);
          } catch (error) {
            triggers.splice(triggers.indexOf(trigger), 1);
            throw error;
          }
          return { type: "trigger_saved", trigger: structuredClone(trigger) };
        }
        case "edit_trigger": {
          const trigger = require(action.triggerId);
          const definition = validate(action.definition);
          variables(
            definition,
            sourcesOf(trigger.id).map((source) => source.definition),
          );
          trigger.definition = definition;
          trigger.updatedAt = at;
          return { type: "trigger_saved", trigger: structuredClone(trigger) };
        }
        case "delete_trigger": {
          const trigger = require(action.triggerId);
          const name = host.workflowsUsing(trigger.id)[0];
          if (name !== undefined)
            host.fail({
              kind: "invalid",
              message: `The automation ${name} uses this trigger. Archive it or change its trigger first.`,
            });
          for (const source of sourcesOf(trigger.id)) sources.splice(sources.indexOf(source), 1);
          triggers.splice(triggers.indexOf(trigger), 1);
          deliveries.delete(trigger.id);
          return { type: "trigger_deleted", trigger };
        }
        case "save_trigger_source": {
          const trigger = require(action.triggerId);
          if (action.sourceId === null) {
            const source = addSource(trigger, action.source, at);
            return { type: "trigger_source_saved", source: structuredClone(source) };
          }
          const source = requireSource(action.sourceId);
          const definition = validateSource(action.source.definition);
          if (definition.kind !== source.definition.kind)
            host.fail({
              kind: "invalid",
              message: "A source's kind can't change. Add a new source instead.",
            });
          secretOf(action.source);
          check(trigger, source.id, definition);
          if (
            source.poll !== null &&
            (action.source.includeExisting ||
              JSON.stringify(source.definition) !== JSON.stringify(definition))
          )
            source.poll = {
              ...starting(action.source.includeExisting ? null : at - CLOCK_ALLOWANCE, at),
              lastPolledAt: source.poll.lastPolledAt,
            };
          source.definition = definition;
          source.updatedAt = at;
          return { type: "trigger_source_saved", source: structuredClone(source) };
        }
        case "enable_trigger_source": {
          const source = requireSource(action.sourceId);
          if (!source.enabled) {
            source.enabled = true;
            if (source.poll !== null)
              source.poll = {
                ...starting(at - CLOCK_ALLOWANCE, at),
                lastPolledAt: source.poll.lastPolledAt,
              };
            source.updatedAt = at;
          }
          return { type: "trigger_source_saved", source: structuredClone(source) };
        }
        case "pause_trigger_source": {
          const source = requireSource(action.sourceId);
          if (source.enabled) {
            source.enabled = false;
            source.updatedAt = at;
          }
          return { type: "trigger_source_saved", source: structuredClone(source) };
        }
        case "delete_trigger_source": {
          const source = requireSource(action.sourceId);
          sources.splice(sources.indexOf(source), 1);
          return { type: "trigger_source_deleted", source };
        }
      }
    },
  };
}
