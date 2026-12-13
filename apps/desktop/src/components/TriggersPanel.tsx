import { repositoryLabel } from "../lib/repository";
import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useRepositories, useTriggerDeliveries, useTriggers } from "../api/queries";
import type { DeliveryId } from "../bindings/DeliveryId";
import type { DeliveryStatus } from "../bindings/DeliveryStatus";
import type { GithubWatch } from "../bindings/GithubWatch";
import type { HttpAuth } from "../bindings/HttpAuth";
import type { SourceDefinition } from "../bindings/SourceDefinition";
import type { SourceSummary } from "../bindings/SourceSummary";
import type { Trigger } from "../bindings/Trigger";
import type { MatchRule } from "../bindings/MatchRule";
import { conditionsOf, describeCondition } from "../lib/triggerConditions";
import { ConditionFields } from "./ConditionFields";
import type { TriggerBinding } from "../bindings/TriggerBinding";
import type { TriggerDefinition } from "../bindings/TriggerDefinition";
import type { TriggerDelivery } from "../bindings/TriggerDelivery";
import type { TriggerId } from "../bindings/TriggerId";
import type { TriggerSource } from "../bindings/TriggerSource";
import type { TriggerSummary } from "../bindings/TriggerSummary";
import type { TriggerVariable } from "../bindings/TriggerVariable";
import type { WorkflowConclusion } from "../bindings/WorkflowConclusion";
import { absoluteDate, relativeTime } from "../lib/format";
import { Badge, type BadgeTone } from "./Badge";
import { Box, BoxActions, BoxFootnote, BoxHeader, BoxTitle } from "./Box";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { CopyButton } from "./CopyButton";
import { DescriptionList } from "./DescriptionList";
import { Disclosure } from "./Disclosure";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { FieldRow } from "./FieldRow";
import { IconButton } from "./IconButton";
import { CloseIcon, PlusIcon } from "./Icons";
import { Modal } from "./Modal";
import { Notice } from "./Notice";
import { RadioGroup } from "./RadioGroup";
import { SegmentedControl } from "./SegmentedControl";
import { Select } from "./Select";
import { TextInput } from "./TextInput";

type Kind = SourceDefinition["kind"];

const kinds: readonly { value: Kind; label: string; description: string }[] = [
  {
    value: "github",
    label: "GitHub",
    description: "An issue gets a label, a deployment or workflow run finishes, a release ships.",
  },
  {
    value: "http",
    label: "A webhook is received",
    description: "MergeTray receives a webhook from a service such as Grafana or Sentry.",
  },
  {
    value: "link",
    label: "A link or command",
    description: "Shortcuts, Raycast, or a script on this Mac.",
  },
];

/** What the person is doing in a dialog, if anything. */
type CreationStep =
  | { step: "start" }
  | { step: "source"; name: string; kind: Kind }
  | { step: "ready"; triggerId: TriggerId; secret: string | null };

type Step =
  | { step: "start" }
  | { step: "use"; triggerId: TriggerId }
  | { step: "edit"; trigger: Trigger }
  | { step: "add-source"; trigger: Trigger }
  | { step: "edit-source"; trigger: Trigger; source: TriggerSource };

/** A trigger node's details: its sources, what uses it, and deliveries. */
export function TriggersPanel({
  triggerId,
  onOpenWorkflows,
}: {
  triggerId: TriggerId;
  onOpenWorkflows: () => void;
}) {
  const query = useTriggers();
  const [step, setStep] = useState<Step | null>(null);
  const close = () => {
    setStep(null);
  };
  const summaryOf = (id: TriggerId) => query.data?.find((summary) => summary.trigger.id === id);
  const summary = summaryOf(triggerId);
  return (
    <div className="settings-panel">
      {query.isError && <ErrorNotice error={apiErrorOf(query.error)} />}
      {summary !== undefined && <TriggerCard summary={summary} onStep={setStep} />}
      {step?.step === "use" &&
        (() => {
          const summary = summaryOf(step.triggerId);
          return summary === undefined ? null : (
            <UseDialog summary={summary} onClose={close} onOpenWorkflows={onOpenWorkflows} />
          );
        })()}
      {step?.step === "edit" &&
        (() => {
          const summary = summaryOf(step.trigger.id);
          return summary === undefined ? null : <TriggerDialog summary={summary} onClose={close} />;
        })()}
      {step?.step === "add-source" && (
        <SourceDialog mode={{ kind: "add", trigger: step.trigger }} onClose={close} />
      )}
      {step?.step === "edit-source" && (
        <SourceDialog
          mode={{ kind: "edit", trigger: step.trigger, source: step.source }}
          onClose={close}
        />
      )}
    </div>
  );
}

/** Shared creation flow; the caller keeps its draft mounted underneath. */
export function NewTriggerDialog({
  onClose,
  onCreated,
  useInDraft = false,
}: {
  onClose: () => void;
  onCreated: (triggerId: TriggerId) => void;
  useInDraft?: boolean;
}) {
  const query = useTriggers();
  const [step, setStep] = useState<CreationStep>({ step: "start" });
  if (step.step === "start")
    return (
      <StartDialog
        onClose={onClose}
        onNext={(name, kind) => {
          setStep({ step: "source", name, kind });
        }}
      />
    );
  if (step.step === "source")
    return (
      <SourceDialog
        mode={{ kind: "create", name: step.name, sourceKind: step.kind }}
        onClose={onClose}
        onBack={() => {
          setStep({ step: "start" });
        }}
        onSaved={(triggerId, secret) => {
          setStep({ step: "ready", triggerId, secret });
        }}
      />
    );
  const summary = query.data?.find(({ trigger }) => trigger.id === step.triggerId);
  if (summary === undefined)
    return (
      <Modal open title="New trigger" onClose={onClose}>
        {query.isError ? (
          <ErrorNotice error={apiErrorOf(query.error)} />
        ) : (
          <p className="text-[var(--text-muted)]">Loading the new trigger…</p>
        )}
      </Modal>
    );
  return (
    <ReadyDialog
      summary={summary}
      secret={step.secret}
      onClose={onClose}
      onNext={() => {
        onCreated(step.triggerId);
      }}
      nextLabel={useInDraft ? "Use trigger" : "Next"}
    />
  );
}

/** Step 1: a name, and where its events come from. */
function StartDialog({
  onClose,
  onNext,
}: {
  onClose: () => void;
  onNext: (name: string, kind: Kind) => void;
}) {
  const [name, setName] = useState("");
  const [kind, setKind] = useState<Kind>("github");
  const canNext = name.trim() !== "";
  return (
    <Modal
      open
      title="New trigger"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            size="large"
            disabled={!canNext}
            onClick={() => {
              onNext(name, kind);
            }}
          >
            Next
          </Button>
        </>
      }
    >
      <Field label="Name" required>
        <TextInput
          label="Name"
          value={name}
          autoFocus
          placeholder="e.g. Issues for agents"
          onChange={setName}
        />
      </Field>
      <Field label="Where it happens">
        <RadioGroup
          label="Where it happens"
          size="compact"
          className="flex-col"
          value={kind}
          onChange={setKind}
          options={kinds}
        />
      </Field>
    </Modal>
  );
}

function randomSecret(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(24));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

type WatchKind = GithubWatch["kind"];

const watchKinds: readonly WatchKind[] = [
  "issue_labeled",
  "deployment_status",
  "workflow_run",
  "release_published",
];

const conclusions: readonly WorkflowConclusion[] = ["success", "failure", "cancelled", "timed_out"];

type SourceMode =
  | { kind: "create"; name: string; sourceKind: Kind }
  | { kind: "add"; trigger: Trigger }
  | { kind: "edit"; trigger: Trigger; source: TriggerSource };

/**
 * Step 2, and adding or editing a source later: only what that kind of
 * source needs. Creating a trigger saves it with this, its first source.
 */
function SourceDialog({
  mode,
  onClose,
  onBack,
  onSaved,
}: {
  mode: SourceMode;
  onClose: () => void;
  onBack?: () => void;
  onSaved?: (triggerId: TriggerId, secret: string | null) => void;
}) {
  const save = useDispatch();
  const repositories =
    useRepositories()
      .data?.map((view) => view.repository)
      .filter((repository) => repository.repo !== null) ?? [];
  const existing = mode.kind === "edit" ? mode.source.definition : null;
  const [kind, setKind] = useState<Kind>(
    mode.kind === "create" ? mode.sourceKind : (existing?.kind ?? "github"),
  );
  const github = existing?.kind === "github" ? existing : null;
  const http = existing?.kind === "http" ? existing : null;
  const watch = github?.watch;
  const [repositoryId, setRepositoryId] = useState(github?.repositoryId ?? "");
  const [watchKind, setWatchKind] = useState<WatchKind>(watch?.kind ?? "issue_labeled");
  const [label, setLabel] = useState(watch?.kind === "issue_labeled" ? watch.label : "");
  const [environment, setEnvironment] = useState(
    watch?.kind === "deployment_status" ? watch.environment : "production",
  );
  const [workflow, setWorkflow] = useState(watch?.kind === "workflow_run" ? watch.workflow : "");
  const [conclusion, setConclusion] = useState<WorkflowConclusion | null>(
    watch?.kind === "workflow_run" ? watch.conclusion : "failure",
  );
  const [includeExisting, setIncludeExisting] = useState(false);
  const [authKind, setAuthKind] = useState<HttpAuth["kind"]>(http?.auth.kind ?? "bearer");
  const [header, setHeader] = useState(
    http?.auth.kind === "hmac" ? http.auth.header : "X-Hub-Signature-256",
  );
  const [deliveryKind, setDeliveryKind] = useState<DeliveryId["kind"]>(
    http?.deliveryId.kind ?? "body_hash",
  );
  const [deliveryHeader, setDeliveryHeader] = useState(
    http?.deliveryId.kind === "header" ? http.deliveryId.name : "X-GitHub-Delivery",
  );
  const [deliveryPath, setDeliveryPath] = useState(
    http?.deliveryId.kind === "body_path" ? http.deliveryId.path : "",
  );
  // A new source gets a fresh secret; editing keeps the current one unless
  // the person replaces it.
  const [secret, setSecret] = useState(mode.kind === "edit" ? "" : randomSecret());

  // Repositories may load after the dialog opens; until one is chosen, the
  // first is the one shown.
  const repository = repositoryId !== "" ? repositoryId : (repositories[0]?.id ?? "");
  const chosenWatch = ((): GithubWatch => {
    switch (watchKind) {
      case "issue_labeled":
        return { kind: watchKind, label };
      case "deployment_status":
        return { kind: watchKind, environment };
      case "workflow_run":
        return { kind: watchKind, workflow, conclusion };
      case "release_published":
        return { kind: watchKind };
    }
  })();
  const definition = ((): SourceDefinition => {
    switch (kind) {
      case "github":
        return { kind, repositoryId: repository, watch: chosenWatch };
      case "http":
        return {
          kind,
          auth: authKind === "hmac" ? { kind: "hmac", header } : { kind: "bearer" },
          deliveryId:
            deliveryKind === "header"
              ? { kind: "header", name: deliveryHeader }
              : deliveryKind === "body_path"
                ? { kind: "body_path", path: deliveryPath }
                : { kind: "body_hash" },
        };
      case "link":
        return { kind };
    }
  })();
  const filled =
    kind === "github"
      ? repository !== "" &&
        (watchKind !== "issue_labeled" || label.trim() !== "") &&
        (watchKind !== "deployment_status" || environment.trim() !== "") &&
        (watchKind !== "workflow_run" || workflow.trim() !== "")
      : mode.kind === "edit" || secret.trim() !== "";
  const canSave = filled && !save.isPending;
  const sent = kind === "github" || secret.trim() === "" ? null : secret.trim();
  const source = { definition, secret: sent, includeExisting };
  const submit = () => {
    if (mode.kind === "create") {
      save.mutate(
        {
          type: "create_trigger",
          definition: { name: mode.name, matchRule: null, bindings: [] },
          source,
        },
        {
          onSuccess: (outcome) => {
            if (outcome.type === "trigger_saved") onSaved?.(outcome.trigger.id, sent);
          },
        },
      );
      return;
    }
    save.mutate(
      {
        type: "save_trigger_source",
        triggerId: mode.trigger.id,
        sourceId: mode.kind === "edit" ? mode.source.id : null,
        source,
      },
      { onSuccess: onClose },
    );
  };

  const title =
    mode.kind === "create"
      ? mode.name
      : mode.kind === "add"
        ? `Add a source to ${mode.trigger.definition.name}`
        : `Edit source of ${mode.trigger.definition.name}`;
  return (
    <Modal
      open
      busy={save.isPending}
      title={title}
      onClose={onClose}
      footer={
        <>
          {onBack !== undefined ? (
            <Button variant="outline" size="large" disabled={save.isPending} onClick={onBack}>
              Back
            </Button>
          ) : (
            <Button variant="outline" size="large" disabled={save.isPending} onClick={onClose}>
              Cancel
            </Button>
          )}
          <Button
            loading={save.isPending}
            variant="solid"
            size="large"
            disabled={!canSave}
            onClick={submit}
          >
            {save.isPending
              ? "Saving…"
              : mode.kind === "create"
                ? "Create trigger"
                : mode.kind === "add"
                  ? "Add source"
                  : "Save source"}
          </Button>
        </>
      }
    >
      {mode.kind === "add" && (
        <Field label="Where it happens">
          <Select
            label="Where it happens"
            fill
            value={kind}
            onChange={(value) => {
              setKind(kinds.find((option) => option.value === value)?.value ?? "github");
            }}
            options={kinds.map(({ value, label }) => ({ value, label }))}
          />
        </Field>
      )}
      {kind === "github" && (
        <>
          <p className="text-[var(--text-muted)]">
            MergeTray checks GitHub through gh about once a minute while it runs.
          </p>
          <Field label="Repository" required>
            {repositories.length === 0 ? (
              <p className="text-[var(--text-muted)]">Add a repository first.</p>
            ) : (
              <Select
                label="Repository"
                fill
                value={repository}
                onChange={setRepositoryId}
                options={repositories.map((repository) => ({
                  value: repository.id,
                  label: repositoryLabel(repository),
                }))}
              />
            )}
          </Field>
          <Field label="When">
            <Select
              label="When"
              fill
              value={watchKind}
              onChange={(value) => {
                setWatchKind(watchKinds.find((option) => option === value) ?? "issue_labeled");
              }}
              options={[
                { value: "issue_labeled", label: "An issue gets a label" },
                { value: "deployment_status", label: "A deployment's status changes" },
                { value: "workflow_run", label: "A workflow run finishes" },
                { value: "release_published", label: "A release is published" },
              ]}
            />
          </Field>
          {watchKind === "issue_labeled" && (
            <Field label="Label" required help="Opened with the label, or given it later.">
              <TextInput label="Label" value={label} placeholder="e.g. agent" onChange={setLabel} />
            </Field>
          )}
          {watchKind === "deployment_status" && (
            <Field label="Environment" required>
              <TextInput label="Environment" value={environment} onChange={setEnvironment} />
            </Field>
          )}
          {watchKind === "workflow_run" && (
            <FieldRow>
              <Field label="Workflow" required help="Its name, or file name like ci.yml.">
                <TextInput
                  label="Workflow"
                  value={workflow}
                  placeholder="e.g. CI"
                  onChange={setWorkflow}
                />
              </Field>
              <Field label="Conclusion">
                <Select
                  label="Conclusion"
                  fill
                  value={conclusion ?? "any"}
                  onChange={(value) => {
                    setConclusion(conclusions.find((option) => option === value) ?? null);
                  }}
                  options={[
                    { value: "any", label: "Any" },
                    ...conclusions.map((option) => ({
                      value: option,
                      label: option.replace("_", " "),
                    })),
                  ]}
                />
              </Field>
            </FieldRow>
          )}
          <Checkbox
            checked={includeExisting}
            onChange={setIncludeExisting}
            label="Include existing"
            description={
              mode.kind === "edit"
                ? "Read again what GitHub lists now. Nothing runs twice."
                : "Also run on what GitHub lists now. Otherwise, start from now."
            }
          />
        </>
      )}
      {kind === "http" && (
        <>
          <p className="text-[var(--text-muted)]">
            The service posts to a URL on this Mac, signed with a secret you share with it.
          </p>
          <Field label="Authentication">
            <SegmentedControl
              label="Authentication"
              value={authKind}
              onChange={setAuthKind}
              options={[
                { value: "bearer", label: "Bearer token" },
                { value: "hmac", label: "HMAC signature" },
              ]}
            />
          </Field>
          {authKind === "hmac" && (
            <Field
              label="Signature header"
              required
              help="Hex HMAC-SHA256 of the body. sha256= is fine."
            >
              <TextInput label="Signature header" value={header} mono onChange={setHeader} />
            </Field>
          )}
          <SecretField secret={secret} mode={mode.kind} onChange={setSecret} />
          <Field
            label="Delivery ID"
            help="A value unique to each delivery. A repeated ID is recorded once."
          >
            <Select
              label="Delivery ID"
              fill
              value={deliveryKind}
              onChange={(value) => {
                setDeliveryKind(
                  value === "header" ? value : value === "body_path" ? value : "body_hash",
                );
              }}
              options={[
                { value: "body_hash", label: "The body's hash" },
                { value: "header", label: "A header" },
                { value: "body_path", label: "A value in the body" },
              ]}
            />
          </Field>
          {deliveryKind === "header" && (
            <TextInput
              label="Delivery ID header"
              value={deliveryHeader}
              mono
              onChange={setDeliveryHeader}
            />
          )}
          {deliveryKind === "body_path" && (
            <TextInput
              label="Delivery ID path"
              value={deliveryPath}
              mono
              placeholder="e.g. alerts[0].fingerprint"
              onChange={setDeliveryPath}
            />
          )}
        </>
      )}
      {kind === "link" && (
        <>
          <p className="text-[var(--text-muted)]">
            A mergetray:// link or the mergetray command runs it, with this token.
          </p>
          <SecretField secret={secret} mode={mode.kind} onChange={setSecret} />
        </>
      )}
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
    </Modal>
  );
}

// Only creating a trigger shows the secret again after saving.
const secretHelp: Record<SourceMode["kind"], string> = {
  create: "You'll see it once more, after saving.",
  add: "Copy it now: it isn't shown again.",
  edit: "Leave blank to keep the current one. Copy a new one now.",
};

function SecretField({
  secret,
  mode,
  onChange,
}: {
  secret: string;
  mode: SourceMode["kind"];
  onChange: (secret: string) => void;
}) {
  const editing = mode === "edit";
  return (
    <Field label="Secret" required={!editing} help={secretHelp[mode]}>
      <div className="row">
        <TextInput
          className="grow"
          label="Secret"
          value={secret}
          mono
          noAutoCorrect
          placeholder={editing ? "Unchanged" : "At least 16 characters"}
          onChange={onChange}
        />
        <Button
          variant="outline"
          size="large"
          onClick={() => {
            onChange(randomSecret());
          }}
        >
          Generate
        </Button>
      </div>
    </Field>
  );
}

/**
 * Step 3: the trigger is saved. How to send to it, with the secret shown
 * this once, and the variables it gives an automation.
 */
function ReadyDialog({
  summary,
  secret,
  onClose,
  onNext,
  nextLabel,
}: {
  summary: TriggerSummary;
  secret: string | null;
  onClose: () => void;
  onNext: () => void;
  nextLabel: string;
}) {
  const save = useDispatch();
  const definition = summary.trigger.definition;
  const source = summary.sources[0];
  const freeForm = summary.sources.some(({ source }) => source.definition.kind !== "github");
  const [bindings, setBindings] = useState<TriggerBinding[]>(definition.bindings);
  const [matchRule, setMatchRule] = useState<MatchRule | null>(definition.matchRule);
  const next = () => {
    if (!freeForm) {
      onNext();
      return;
    }
    save.mutate(
      {
        type: "edit_trigger",
        triggerId: summary.trigger.id,
        definition: {
          name: definition.name,
          matchRule,
          bindings,
        },
      },
      { onSuccess: onNext },
    );
  };
  return (
    <Modal
      open
      size="wide"
      busy={save.isPending}
      title={`${definition.name} is ready`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={save.isPending} onClick={onClose}>
            Done
          </Button>
          <Button
            loading={save.isPending}
            variant="solid"
            size="large"
            disabled={save.isPending}
            onClick={next}
          >
            {save.isPending ? "Saving…" : nextLabel}
          </Button>
        </>
      }
    >
      {source !== undefined && <HowToSend summary={source} secret={secret} />}
      {freeForm ? (
        <VariableFields
          provided={[]}
          bindings={bindings}
          onBindings={setBindings}
          matchRule={matchRule}
          onMatchRule={setMatchRule}
        />
      ) : (
        <ProvidedVariables variables={summary.variables} />
      )}
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
    </Modal>
  );
}

/** How to send to a new HTTP or link source, with its secret. */
function HowToSend({ summary, secret }: { summary: SourceSummary; secret: string | null }) {
  const { definition } = summary.source;
  const withSecret = (text: string) => (secret === null ? text : text.replace("SECRET", secret));
  if (definition.kind === "github") return null;
  return (
    <section className="flex flex-col gap-2">
      <strong>How to send</strong>
      {definition.kind === "http" ? (
        <>
          <CopyLine label="URL" text={summary.url ?? "The app's local port isn't open."} />
          {secret !== null && <CopyLine label="Secret" text={secret} />}
          <p className="text-[var(--text-muted)]">{tunnelNote}</p>
        </>
      ) : (
        <>
          {summary.link !== null && <CopyLine label="Link" text={withSecret(summary.link)} />}
          {summary.command !== null && (
            <CopyLine label="Command" text={withSecret(summary.command)} />
          )}
        </>
      )}
      {secret !== null && (
        <p className="text-[var(--text-muted)]">Copy it now: the secret isn&apos;t shown again.</p>
      )}
    </section>
  );
}

const tunnelNote =
  "Only this Mac can reach it. A service elsewhere needs a tunnel you run, such as ngrok or Tailscale Funnel.";

function ProvidedVariables({ variables }: { variables: TriggerVariable[] }) {
  return (
    <section className="flex flex-col gap-2">
      <strong>Variables</strong>
      <p className="text-[var(--text-muted)]">Use these in a workflow&apos;s instructions.</p>
      <DescriptionList
        density="compact"
        items={variables.map(({ name, path }) => ({
          term: <code className="mono">{`{{${name}}}`}</code>,
          value: <span className="mono text-[var(--text-muted)]">{path}</span>,
        }))}
      />
    </section>
  );
}

/** Bindings typed as paths, and the optional match rule. */
function VariableFields({
  provided,
  bindings,
  onBindings,
  matchRule,
  onMatchRule,
}: {
  provided: TriggerVariable[];
  bindings: TriggerBinding[];
  onBindings: (bindings: TriggerBinding[]) => void;
  matchRule: MatchRule | null;
  onMatchRule: (rule: MatchRule | null) => void;
}) {
  const setBinding = (index: number, change: Partial<TriggerBinding>) => {
    onBindings(bindings.map((binding, at) => (at === index ? { ...binding, ...change } : binding)));
  };
  return (
    <>
      <fieldset className="flex flex-col gap-2">
        <legend>Variables</legend>
        <p className="text-[var(--text-muted)]">
          {provided.length > 0
            ? `From GitHub: ${provided.map(({ name }) => `{{${name}}}`).join(", ")}. Add more from the body.`
            : "Name values in the body, such as alerts[0].labels.alertname, to use as {{name}}."}
        </p>
        {bindings.map((binding, index) => (
          <div className="grid grid-cols-[1fr_14rem_auto] items-center gap-2" key={index}>
            <TextInput
              fill
              label="Path"
              value={binding.path}
              mono
              placeholder="Path in the body"
              onChange={(path) => {
                setBinding(index, { path });
              }}
            />
            <TextInput
              fill
              label="Variable"
              value={binding.variable}
              mono
              placeholder="variable_name"
              onChange={(variable) => {
                setBinding(index, { variable });
              }}
            />
            <IconButton
              size="large"
              label="Remove variable"
              onClick={() => {
                onBindings(bindings.filter((_, at) => at !== index));
              }}
            >
              <CloseIcon />
            </IconButton>
          </div>
        ))}
        <div>
          <Button
            variant="outline"
            size="standard"
            iconLeft={<PlusIcon />}
            onClick={() => {
              onBindings([...bindings, { path: "", variable: "" }]);
            }}
          >
            Add variable
          </Button>
        </div>
      </fieldset>
      <ConditionFields rule={matchRule} onChange={onMatchRule} />
    </>
  );
}

/** Connect configured triggers from the workflow editor. */
function UseDialog({
  summary,
  onClose,
  onOpenWorkflows,
}: {
  summary: TriggerSummary;
  onClose: () => void;
  onOpenWorkflows: () => void;
}) {
  return (
    <Modal
      open
      title={`Use ${summary.trigger.definition.name}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Close
          </Button>
          <Button variant="solid" size="large" onClick={onOpenWorkflows}>
            Open workflows
          </Button>
        </>
      }
    >
      <p>Choose this trigger in a workflow's trigger step.</p>
    </Modal>
  );
}

/** Edits a trigger's name, variables, and match rule. */
function TriggerDialog({ summary, onClose }: { summary: TriggerSummary; onClose: () => void }) {
  const save = useDispatch();
  const initial = summary.trigger.definition;
  const [name, setName] = useState(initial.name);
  const [bindings, setBindings] = useState<TriggerBinding[]>(initial.bindings);
  const [matchRule, setMatchRule] = useState<MatchRule | null>(initial.matchRule);
  // What the sources provide: what the trigger offers beyond its own bindings.
  const provided = summary.variables.filter(
    ({ name }) => !initial.bindings.some(({ variable }) => variable === name),
  );
  const canSave = name.trim() !== "" && !save.isPending;
  const definition: TriggerDefinition = {
    name,
    matchRule,
    bindings,
  };
  const submit = () => {
    save.mutate(
      { type: "edit_trigger", triggerId: summary.trigger.id, definition },
      { onSuccess: onClose },
    );
  };
  return (
    <Modal
      open
      size="wide"
      busy={save.isPending}
      title={`Edit ${initial.name}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={save.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={save.isPending}
            variant="solid"
            size="large"
            disabled={!canSave}
            onClick={submit}
          >
            {save.isPending ? "Saving…" : "Save trigger"}
          </Button>
        </>
      }
    >
      <Field label="Name" required>
        <TextInput label="Name" value={name} autoFocus onChange={setName} />
      </Field>
      <VariableFields
        provided={provided}
        bindings={bindings}
        onBindings={setBindings}
        matchRule={matchRule}
        onMatchRule={setMatchRule}
      />
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
    </Modal>
  );
}

function TriggerCard({
  summary,
  onStep,
}: {
  summary: TriggerSummary;
  onStep: (step: Step) => void;
}) {
  const remove = useDispatch();
  const { trigger } = summary;
  const definition = trigger.definition;
  return (
    <Box>
      <BoxHeader>
        <BoxTitle>
          <strong>{definition.name}</strong>
        </BoxTitle>
        <BoxActions>
          <Button
            variant="outline"
            size="compact"
            onClick={() => {
              onStep({ step: "use", triggerId: trigger.id });
            }}
          >
            Use in a workflow
          </Button>
          <Button
            variant="outline"
            size="compact"
            onClick={() => {
              onStep({ step: "edit", trigger });
            }}
          >
            Edit
          </Button>
          <Button
            loading={remove.isPending && remove.variables.type === "delete_trigger"}
            variant="outline"
            size="compact"
            disabled={remove.isPending}
            onClick={() => {
              remove.mutate({ type: "delete_trigger", triggerId: trigger.id });
            }}
          >
            Delete
          </Button>
        </BoxActions>
      </BoxHeader>
      <div className="flex flex-col gap-3 px-3 pb-3">
        {remove.isError && <ErrorNotice error={apiErrorOf(remove.error)} />}
        <div className="flex flex-col gap-2">
          <div className="row">
            <strong className="grow">Sources</strong>
            <Button
              variant="outline"
              size="compact"
              iconLeft={<PlusIcon />}
              onClick={() => {
                onStep({ step: "add-source", trigger });
              }}
            >
              Add source
            </Button>
          </div>
          {summary.sources.length === 0 ? (
            <p className="text-[var(--text-muted)]">None. Nothing reaches this trigger.</p>
          ) : (
            <ul className="automation-runs">
              {summary.sources.map((source) => (
                <SourceRow
                  key={source.source.id}
                  summary={source}
                  onEdit={() => {
                    onStep({ step: "edit-source", trigger, source: source.source });
                  }}
                />
              ))}
            </ul>
          )}
        </div>
        <DescriptionList
          items={[
            {
              term: "Variables",
              value:
                summary.variables.length === 0
                  ? "None"
                  : summary.variables.map(({ name }) => `{{${name}}}`).join(", "),
            },
            ...(definition.matchRule === null
              ? []
              : [
                  {
                    term: "Only when",
                    value: conditionsOf(definition.matchRule).map(describeCondition).join("; "),
                  },
                ]),
            {
              term: "Automations",
              value: summary.workflows.length === 0 ? "None" : summary.workflows.join(", "),
            },
          ]}
        />
        <Disclosure title="Deliveries">
          <Deliveries triggerId={trigger.id} sources={summary.sources} />
        </Disclosure>
      </div>
      <BoxFootnote>Updated {relativeTime(trigger.updatedAt)}</BoxFootnote>
    </Box>
  );
}

function sourceStatus(source: TriggerSource): { label: string; tone: BadgeTone } {
  if (!source.enabled) return { label: "paused", tone: "muted" };
  if (source.poll === null) return { label: "on", tone: "success" };
  if (source.poll.lastError !== null) return { label: "failing", tone: "danger" };
  return { label: "polling", tone: "success" };
}

function authLabel(auth: HttpAuth): string {
  return auth.kind === "hmac"
    ? `HMAC-SHA256 signature in ${auth.header}`
    : "Bearer token in Authorization";
}

function deliveryIdLabel(deliveryId: DeliveryId): string {
  switch (deliveryId.kind) {
    case "header":
      return `${deliveryId.name} header, else the body's hash`;
    case "body_path":
      return `${deliveryId.path} in the body, else the body's hash`;
    case "body_hash":
      return "The body's hash";
  }
}

/** A command that posts a test delivery, signed the way the source expects. */
function curlExample(url: string | null, auth: HttpAuth): string {
  const to = url ?? "<url>";
  const body = `body='{"status":"firing"}'`;
  if (auth.kind === "bearer")
    return `${body}\ncurl -X POST '${to}' \\\n  -H "Authorization: Bearer $SECRET" -d "$body"`;
  return `${body}\nsig=$(printf %s "$body" | openssl dgst -sha256 -hmac "$SECRET" | sed 's/^.* //')\ncurl -X POST '${to}' \\\n  -H "${auth.header}: sha256=$sig" -d "$body"`;
}

function SourceRow({ summary, onEdit }: { summary: SourceSummary; onEdit: () => void }) {
  const change = useDispatch();
  const { source } = summary;
  const status = sourceStatus(source);
  const polled = source.poll?.lastPolledAt ?? null;
  return (
    <li className="automation-run">
      <div className="row">
        <Badge tone={status.tone}>{status.label}</Badge>
        <span className="grow truncate">{summary.description}</span>
        <Button variant="outline" size="compact" disabled={change.isPending} onClick={onEdit}>
          Edit
        </Button>
        <Button
          loading={change.isPending && change.variables.type !== "delete_trigger_source"}
          variant="outline"
          size="compact"
          disabled={change.isPending}
          onClick={() => {
            change.mutate(
              source.enabled
                ? { type: "pause_trigger_source", sourceId: source.id }
                : { type: "enable_trigger_source", sourceId: source.id },
            );
          }}
        >
          {source.enabled ? "Pause" : "Resume"}
        </Button>
        <Button
          loading={change.isPending && change.variables.type === "delete_trigger_source"}
          variant="outline"
          size="compact"
          disabled={change.isPending}
          onClick={() => {
            change.mutate({ type: "delete_trigger_source", sourceId: source.id });
          }}
        >
          Delete
        </Button>
      </div>
      {source.poll !== null && (
        <span className="text-[var(--text-muted)]">
          {polled === null ? (
            "Not checked yet."
          ) : (
            <>
              Checked <span title={absoluteDate(polled)}>{relativeTime(polled)}</span>
              {source.poll.lastError === null && `, ${String(source.poll.lastDelivered)} new`}
              {source.poll.failures > 1 && `, ${String(source.poll.failures)} failures in a row`}
            </>
          )}
        </span>
      )}
      {source.poll?.lastError != null && (
        <Notice tone="danger" size="compact">
          <p>{source.poll.lastError}</p>
        </Notice>
      )}
      {source.definition.kind === "http" && (
        <>
          <CopyLine label="URL" text={summary.url ?? "The app's local port isn't open."} />
          <Disclosure title="Details" size="compact">
            <div className="flex flex-col gap-2">
              <DescriptionList
                density="compact"
                items={[
                  { term: "Authentication", value: authLabel(source.definition.auth) },
                  { term: "Delivery ID", value: deliveryIdLabel(source.definition.deliveryId) },
                ]}
              />
              <p className="text-[var(--text-muted)]">{tunnelNote}</p>
              <pre className="mono text-[12px] whitespace-pre-wrap">
                {curlExample(summary.url, source.definition.auth)}
              </pre>
            </div>
          </Disclosure>
        </>
      )}
      {source.definition.kind === "link" && (
        <>
          {summary.link !== null && <CopyLine label="Link" text={summary.link} />}
          {summary.command !== null && <CopyLine label="Command" text={summary.command} />}
          <p className="text-[var(--text-muted)]">
            Replace SECRET with the token. Each key=value becomes a field of the body.
          </p>
        </>
      )}
      {change.isError && <ErrorNotice error={apiErrorOf(change.error)} />}
    </li>
  );
}

/** One line to paste elsewhere, with a button that copies it. */
function CopyLine({ label, text }: { label: string; text: string }) {
  return (
    <div className="flex items-start gap-2">
      <span className="w-20 shrink-0 text-[var(--text-muted)]">{label}</span>
      <code className="mono min-w-0 flex-1 text-[12px] break-all select-text">{text}</code>
      <CopyButton text={text} what={label.toLowerCase()} />
    </div>
  );
}

const statusTone: Record<DeliveryStatus, BadgeTone> = {
  accepted: "success",
  duplicate: "muted",
  unmatched: "neutral",
  rejected: "danger",
};

function Deliveries({ triggerId, sources }: { triggerId: TriggerId; sources: SourceSummary[] }) {
  const query = useTriggerDeliveries(triggerId);
  if (query.isError) return <ErrorNotice error={apiErrorOf(query.error)} />;
  if (query.data === undefined) return null;
  if (query.data.length === 0)
    return <p className="text-[var(--text-muted)]">Nothing has arrived yet.</p>;
  return (
    <ul className="automation-runs">
      {query.data.map((delivery) => (
        <DeliveryRow
          key={delivery.actionId}
          delivery={delivery}
          source={sources.find(({ source }) => source.id === delivery.sourceId)}
        />
      ))}
    </ul>
  );
}

function DeliveryRow({
  delivery,
  source,
}: {
  delivery: TriggerDelivery;
  source: SourceSummary | undefined;
}) {
  const payload =
    delivery.event?.payload.type === "external_event_received"
      ? delivery.event.payload.payload
      : null;
  return (
    <li className="automation-run">
      <div className="row">
        <Badge tone={delivery.status === null ? "danger" : statusTone[delivery.status]}>
          {delivery.status ?? "error"}
        </Badge>
        <span title={absoluteDate(delivery.receivedAt)}>{relativeTime(delivery.receivedAt)}</span>
        {delivery.externalId !== null && (
          <span className="mono truncate text-[var(--text-muted)]">{delivery.externalId}</span>
        )}
        {delivery.sourceId !== null && (
          <span className="text-[var(--text-muted)]">
            from {source?.description ?? "a deleted source"}
          </span>
        )}
      </div>
      {delivery.detail !== null && <span>{delivery.detail}</span>}
      {payload !== null && (
        <Disclosure title="Body" size="compact">
          <pre className="mono text-[12px] whitespace-pre-wrap">
            {JSON.stringify(payload, null, 2)}
          </pre>
        </Disclosure>
      )}
    </li>
  );
}
