import { repositoryLabel } from "../lib/repository";
import { useState } from "react";
import { useRepositories } from "../api/queries";
import type { Settings } from "../bindings/Settings";
import type { SessionAction } from "../bindings/SessionAction";
import { SettingsGroup } from "./SettingsGroup";
import { Select } from "./Select";

const actions: { value: SessionAction; label: string }[] = [
  { value: "stream_work", label: "Start work" },
  { value: "issue_work", label: "Work on issue" },
  { value: "local_review", label: "Review local work" },
  { value: "update_branch", label: "Update branch" },
  { value: "resolve_merge_conflicts", label: "Resolve conflicts" },
  { value: "address_review", label: "Address review" },
  { value: "fix_failing_checks", label: "Fix failing checks" },
  { value: "review_pull_request", label: "Review PR" },
];

export function SessionBehaviorSettings({
  settings,
  disabled,
  onChange,
}: {
  settings: Settings;
  disabled: boolean;
  onChange: (settings: Settings) => void;
}) {
  const repositories = useRepositories().data ?? [];
  const [repositoryId, setRepositoryId] = useState("");
  const repository = repositoryId || null;
  return (
    <SettingsGroup
      id="session-behavior-heading"
      title="Task sessions"
      description="Continue the newest compatible session in the stream, or start a new one."
    >
      <Select
        size="large"
        label="Repository"
        value={repositoryId}
        onChange={setRepositoryId}
        options={[
          { value: "", label: "Streams without a repository" },
          ...repositories.map(({ repository }) => ({
            value: repository.id,
            label: repositoryLabel(repository),
          })),
        ]}
      />
      {actions.map(({ value, label }) => (
        <div key={value} className="flex items-center justify-between gap-3">
          <span>{label}</span>
          <Select
            size="large"
            label={label}
            value={
              settings.sessionReuse.some(
                (item) => item.repositoryId === repository && item.action === value,
              )
                ? "reuse"
                : "new"
            }
            disabled={disabled}
            options={[
              { value: "new", label: "New session" },
              { value: "reuse", label: "Continue session" },
            ]}
            onChange={(mode) => {
              const sessionReuse = settings.sessionReuse.filter(
                (item) => item.repositoryId !== repository || item.action !== value,
              );
              if (mode === "reuse") sessionReuse.push({ repositoryId: repository, action: value });
              onChange({ ...settings, sessionReuse });
            }}
          />
        </div>
      ))}
      <p className="text-[var(--text-muted)]">
        Provider and permissions must match. Reviews continue earlier reviews; tasks with result
        schemas use new sessions. A busy session must finish first.
      </p>
    </SettingsGroup>
  );
}
