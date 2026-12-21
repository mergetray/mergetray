import { useState } from "react";
import { apiErrorOf, backend } from "../api";
import { useAttachedWorkflows, useDispatch, useRepositories, useStreams } from "../api/queries";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import { repositoryLabel } from "../lib/repository";
import { Badge } from "./Badge";
import { HealthBadge } from "./Badges";
import { SettingsGroup } from "./SettingsGroup";
import { Button } from "./Button";
import { DescriptionList } from "./DescriptionList";
import { EmptyState } from "./EmptyState";
import { ErrorNotice } from "./ErrorNotice";
import { Field } from "./Field";
import { FieldRow } from "./FieldRow";
import { ArrowLeftIcon, FolderIcon, PlusIcon } from "./Icons";
import { Menu } from "./Menu";
import { RemoveRepositoryDialog } from "./RemoveRepositoryDialog";
import { RepositoryAgentConfigDialog } from "./RepositoryAgentConfigDialog";
import { Select } from "./Select";
import { Spinner } from "./Spinner";
import { TextArea } from "./TextArea";
import { TextInput } from "./TextInput";

/** Every registered repository, as a list that opens each repository's settings.
 *  Shown as a tab in Settings. */
export function RepositoriesPanel({ onRegisterRepository }: { onRegisterRepository: () => void }) {
  const query = useRepositories();
  const repositories = query.data ?? [];
  const streams = useStreams().data ?? [];
  const workflows = useAttachedWorkflows();
  const [selectedId, setSelectedId] = useState<RepositoryId | null>(null);
  const [removingId, setRemovingId] = useState<RepositoryId | null>(null);

  const countFor = (repositoryId: string) =>
    streams.filter(
      (s) => s.stream.repositoryId === repositoryId && s.effectiveAttention === "active",
    ).length;

  const defaultWorkflowName = (repositoryId: RepositoryId) =>
    workflows.data?.find((workflow) => workflow.defaultFor.includes(repositoryId))?.definition
      .name ?? "—";

  const selected =
    selectedId === null
      ? undefined
      : repositories.find((view) => view.repository.id === selectedId);
  const removing =
    removingId === null
      ? undefined
      : repositories.find((view) => view.repository.id === removingId);

  if (selected !== undefined) {
    return (
      <RepositoryDetail
        key={selected.repository.id}
        view={selected}
        count={countFor(selected.repository.id)}
        onBack={() => {
          setSelectedId(null);
        }}
      />
    );
  }

  return (
    <div className="settings-panel">
      <div className="stream-header">
        <p className="grow text-[var(--text-muted)]">
          Local clones MergeTray works in. Streams and worktrees each belong to one.
        </p>
        <Button
          variant="outline"
          size="standard"
          iconLeft={<PlusIcon />}
          onClick={onRegisterRepository}
        >
          Add repository
        </Button>
      </div>
      {query.error ? (
        <ErrorNotice error={apiErrorOf(query.error)} />
      ) : query.isPending ? (
        <Spinner label="Loading repositories" />
      ) : repositories.length === 0 ? (
        <EmptyState
          size="panel"
          title="No repositories yet"
          description="Add a local git clone to start streams in it."
        />
      ) : (
        <div className="data-table-wrap bg-[var(--surface)]">
          <table className="data-table repository-table">
            <thead>
              <tr>
                <th scope="col">Repository</th>
                <th scope="col">Status</th>
                <th scope="col">Default workflow</th>
                <th scope="col">Active streams</th>
                <th scope="col">Default branch</th>
                <th scope="col">
                  <span className="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {repositories.map((view) => {
                const count = countFor(view.repository.id);
                return (
                  <tr
                    key={view.repository.id}
                    onClick={() => {
                      setSelectedId(view.repository.id);
                    }}
                  >
                    <td>
                      <button type="button" className="repository-row-name">
                        <span className="repository-row-title">
                          {repositoryLabel(view.repository)}
                        </span>
                        <span
                          className="repository-row-path mono truncate"
                          title={view.repository.clonePath}
                        >
                          {view.repository.clonePath}
                        </span>
                      </button>
                    </td>
                    <td>
                      <HealthBadge health={view.health} />
                    </td>
                    <td className="text-[var(--text-muted)]">
                      {defaultWorkflowName(view.repository.id)}
                    </td>
                    <td className="text-[var(--text-muted)]">{count}</td>
                    <td className="text-[var(--text-muted)] mono">
                      {view.repository.defaultBranch}
                    </td>
                    <td
                      className="repository-row-actions-cell"
                      onClick={(event) => {
                        event.stopPropagation();
                      }}
                    >
                      <Menu
                        label={`Actions for ${repositoryLabel(view.repository)}`}
                        icon={<span>…</span>}
                        variant="ghost"
                        align="end"
                        items={[
                          {
                            label: "Remove repository…",
                            onSelect: () => {
                              setRemovingId(view.repository.id);
                            },
                          },
                        ]}
                      />
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {removing !== undefined && (
        <RemoveRepositoryDialog
          repository={removing.repository}
          onClose={() => {
            setRemovingId(null);
          }}
          onRemoved={() => {
            setRemovingId(null);
          }}
        />
      )}
    </div>
  );
}

function RepositoryDetail({
  view,
  count,
  onBack,
}: {
  view: RepositoryView;
  count: number;
  onBack: () => void;
}) {
  const saveCommands = useDispatch();
  const saveFilters = useDispatch();
  const [editTrust, setEditTrust] = useState(false);
  const [launch, setLaunch] = useState(view.repository.launchCommand);
  const [checks, setChecks] = useState(view.repository.checksCommand);
  const [preview, setPreview] = useState(view.repository.previewCommand);
  const [previewUrl, setPreviewUrl] = useState(view.repository.previewUrl);
  const [teardown, setTeardown] = useState(view.repository.previewTeardownCommand);
  const [excludedFiles, setExcludedFiles] = useState(view.repository.excludedFiles.join("\n"));

  const commandsUnchanged =
    launch === view.repository.launchCommand &&
    checks === view.repository.checksCommand &&
    preview === view.repository.previewCommand &&
    teardown === view.repository.previewTeardownCommand &&
    previewUrl === view.repository.previewUrl;

  const filtersUnchanged =
    excludedFiles
      .split("\n")
      .map((pattern) => pattern.trim())
      .filter(Boolean)
      .join("\n") === view.repository.excludedFiles.join("\n");

  const trustStatus =
    view.repository.agentConfigTrusted === true
      ? { label: "Trusted", tone: "success" as const }
      : view.repository.agentConfigTrusted === false
        ? { label: "Skipped", tone: "muted" as const }
        : view.codexConfigTrusted
          ? { label: "Trusted in Codex", tone: "success" as const }
          : { label: "Ask on launch", tone: "muted" as const };

  return (
    <div className="settings-panel">
      <div>
        <Button variant="ghost" size="compact" iconLeft={<ArrowLeftIcon />} onClick={onBack}>
          Back to repositories
        </Button>
      </div>

      <div className="repository-detail-header">
        <div className="repository-detail-heading">
          <FolderIcon />
          <h2>{repositoryLabel(view.repository)}</h2>
          <HealthBadge health={view.health} />
        </div>
        {view.health !== "clone_missing" && (
          <Button
            variant="outline"
            size="standard"
            iconLeft={<FolderIcon />}
            onClick={() => void backend.revealPath(view.repository.clonePath)}
          >
            Show in Finder
          </Button>
        )}
      </div>

      <SettingsGroup
        id="repo-overview-heading"
        title="Overview"
        description="Where this repository lives."
      >
        <DescriptionList
          items={[
            {
              term: "Clone path",
              value: <span className="mono">{view.repository.clonePath}</span>,
            },
            {
              term: "Default branch",
              value: <span className="mono">{view.repository.defaultBranch}</span>,
            },
            {
              term: "Active streams",
              value: String(count),
            },
          ]}
        />
      </SettingsGroup>

      <SettingsGroup
        id="repo-streams-heading"
        title="Streams and agents"
        description="How new streams and agents work here."
      >
        <RepositoryWorkflow repositoryId={view.repository.id} />
        <div className="repository-setting-row">
          <div className="flex min-w-0 flex-col gap-1">
            <div className="flex items-center gap-2">
              <span className="font-medium">Agent project config</span>
              <Badge tone={trustStatus.tone}>{trustStatus.label}</Badge>
            </div>
            <p className="text-[var(--text-muted)]">
              {view.repository.agentConfigTrusted === null && view.codexConfigTrusted
                ? "Codex trusts this repository in its user config. Other agents skip project config until trusted here."
                : "Applies to Codex, Claude Code, Pi, and Antigravity. Lets agents load repository settings, hooks, extensions, and MCP servers."}
            </p>
          </div>
          <Button
            variant="outline"
            size="standard"
            onClick={() => {
              setEditTrust(true);
            }}
          >
            Change
          </Button>
        </div>
        {editTrust && (
          <RepositoryAgentConfigDialog
            repository={view.repository}
            onClose={() => {
              setEditTrust(false);
            }}
            onSaved={() => {
              setEditTrust(false);
            }}
          />
        )}
      </SettingsGroup>

      <SettingsGroup
        id="repo-commands-heading"
        title="Commands"
        description="Shell commands run in a stream’s worktree."
      >
        <form
          className="repository-form"
          onSubmit={(event) => {
            event.preventDefault();
            saveCommands.mutate({
              type: "set_repository_commands",
              repositoryId: view.repository.id,
              launchCommand: launch,
              checksCommand: checks,
              previewCommand: preview,
              previewTeardownCommand: teardown,
              previewUrl,
            });
          }}
        >
          <div className="repository-form-group">
            <h3>Development</h3>
            <FieldRow className="repository-field-row">
              <Field label="Launch app command" help="Starts the app from the stream’s worktree.">
                <TextInput
                  label="Launch app command"
                  value={launch}
                  onChange={setLaunch}
                  mono
                  noAutoCorrect
                />
              </Field>
              <Field label="Run checks command" help="Runs tests or checks in the worktree.">
                <TextInput
                  label="Run checks command"
                  value={checks}
                  onChange={setChecks}
                  mono
                  noAutoCorrect
                />
              </Field>
            </FieldRow>
          </div>

          <div className="repository-form-group">
            <h3>Build and Preview</h3>
            <Field
              label="Preview command"
              help="Starts the stream’s environment from its worktree. Run it from Build and Preview."
            >
              <TextInput
                label="Preview command"
                value={preview}
                onChange={setPreview}
                mono
                noAutoCorrect
              />
            </Field>
            <FieldRow className="repository-field-row">
              <Field
                label="Preview URL"
                help="Optional. Leave empty to infer an address from start output."
              >
                <TextInput
                  label="Preview URL"
                  value={previewUrl}
                  onChange={setPreviewUrl}
                  type="url"
                  mono
                  noAutoCorrect
                />
              </Field>
              <Field
                label="Preview teardown command"
                help="Runs on Teardown and archive. Target only this stream’s resources."
              >
                <TextInput
                  label="Preview teardown command"
                  value={teardown}
                  onChange={setTeardown}
                  mono
                  noAutoCorrect
                />
              </Field>
            </FieldRow>
          </div>

          <div className="repository-form-actions">
            <Button
              loading={saveCommands.isPending}
              variant="solid"
              size="standard"
              type="submit"
              disabled={saveCommands.isPending || commandsUnchanged}
            >
              Save commands
            </Button>
          </div>
          {saveCommands.isError && <ErrorNotice error={apiErrorOf(saveCommands.error)} />}
        </form>
      </SettingsGroup>

      <SettingsGroup
        id="repo-churn-heading"
        title="Code churn"
        description="Files left out of churn in Metrics."
      >
        <form
          className="repository-form"
          onSubmit={(event) => {
            event.preventDefault();
            saveFilters.mutate({
              type: "set_repository_excluded_files",
              repositoryId: view.repository.id,
              patterns: excludedFiles.split("\n"),
            });
          }}
        >
          <Field
            label="Exclude files from churn"
            help="One glob per line, relative to the repository root. Total churn remains visible."
          >
            <TextArea
              label="Exclude files from churn"
              mono
              rows={4}
              value={excludedFiles}
              onChange={setExcludedFiles}
              spellCheck={false}
            />
          </Field>
          <div className="repository-form-actions">
            <Button
              loading={saveFilters.isPending}
              variant="solid"
              size="standard"
              type="submit"
              disabled={saveFilters.isPending || filtersUnchanged}
            >
              Save file filters
            </Button>
          </div>
          {saveFilters.isError && <ErrorNotice error={apiErrorOf(saveFilters.error)} />}
        </form>
      </SettingsGroup>
    </div>
  );
}

function RepositoryWorkflow({ repositoryId }: { repositoryId: RepositoryId }) {
  const workflows = useAttachedWorkflows();
  const save = useDispatch();
  const options = workflows.data
    ?.filter((workflow) => workflow.availableFor.includes(repositoryId))
    .map(({ definition }) => ({ value: definition.id, label: definition.name }));
  const currentOwn = workflows.data?.find((workflow) => workflow.defaultFor.includes(repositoryId));
  const currentReview = workflows.data?.find((workflow) =>
    workflow.reviewDefaultFor.includes(repositoryId),
  );

  return (
    <div className="flex flex-col gap-4">
      <Field label="Default workflow" help="Applies to your new streams in this repository.">
        {workflows.error ? (
          <ErrorNotice error={apiErrorOf(workflows.error)} />
        ) : options === undefined ? (
          <Spinner label="Loading workflows" />
        ) : currentOwn !== undefined ? (
          <Select
            size="large"
            label="Default workflow"
            value={currentOwn.definition.id}
            options={options}
            disabled={save.isPending}
            onChange={(workflowId) => {
              if (workflowId !== currentOwn.definition.id) {
                save.mutate({
                  type: "set_repository_workflow",
                  repositoryId,
                  workflowId,
                  kind: "own_streams",
                });
              }
            }}
          />
        ) : null}
      </Field>
      <Field
        label="Teammate PR workflow"
        help="Applies to pull requests opened by teammates in this repository."
      >
        {options !== undefined && currentReview !== undefined ? (
          <Select
            size="large"
            label="Teammate PR workflow"
            value={currentReview.definition.id}
            options={options}
            disabled={save.isPending}
            onChange={(workflowId) => {
              if (workflowId !== currentReview.definition.id) {
                save.mutate({
                  type: "set_repository_workflow",
                  repositoryId,
                  workflowId,
                  kind: "teammate_pull_requests",
                });
              }
            }}
          />
        ) : null}
        {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
      </Field>
    </div>
  );
}
