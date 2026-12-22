import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamId } from "../bindings/StreamId";
import { draftsChanged, draftsFor, emptyDraft, specsFrom, type ServerDraft } from "../lib/servers";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { CloseIcon, PlusIcon, RefreshIcon } from "./Icons";
import { SettingsGroup } from "./SettingsGroup";
import { TextInput } from "./TextInput";

/** The repository's servers, editable, and a way to have an agent find them again. */
export function RepositoryServers({
  view,
  onOpenStream,
}: {
  view: RepositoryView;
  onOpenStream: (id: StreamId) => void;
}) {
  const save = useDispatch();
  const rediscover = useDispatch();
  const [drafts, setDrafts] = useState(() => draftsFor(view.servers));
  // Once saved (here or by an agent), edit what was saved.
  const savedKey = JSON.stringify(view.servers);
  const [shown, setShown] = useState(savedKey);
  if (shown !== savedKey) {
    setShown(savedKey);
    setDrafts(draftsFor(view.servers));
  }
  const unchanged = !draftsChanged(drafts, view.servers);
  const edit = (key: string, change: Partial<ServerDraft>) => {
    setDrafts((current) =>
      current.map((draft) => (draft.key === key ? { ...draft, ...change } : draft)),
    );
  };
  const field = (draft: ServerDraft, name: "name" | "command" | "teardownCommand" | "url") => {
    const labels = {
      name: "Name",
      command: "Command",
      teardownCommand: "Teardown",
      url: "URL",
    } as const;
    return (
      <TextInput
        label={`${draft.name || "New server"} ${labels[name].toLowerCase()}`}
        placeholder={name === "url" ? "From output" : name === "teardownCommand" ? "None" : ""}
        value={draft[name]}
        onChange={(value) => {
          edit(draft.key, { [name]: value });
        }}
        mono={name !== "name"}
        noAutoCorrect
        size="compact"
      />
    );
  };
  return (
    <SettingsGroup
      id="repo-servers-heading"
      title="Servers"
      description="What Design can run from a stream’s worktree. Each server runs on its own."
    >
      <form
        className="repository-form"
        onSubmit={(event) => {
          event.preventDefault();
          save.mutate({
            type: "set_repository_servers",
            repositoryId: view.repository.id,
            servers: specsFrom(drafts),
          });
        }}
      >
        {drafts.length > 0 && (
          <div className="data-table-wrap">
            <table className="data-table server-table">
              <thead>
                <tr>
                  <th scope="col">Name</th>
                  <th scope="col">Command</th>
                  <th scope="col">Teardown</th>
                  <th scope="col">URL</th>
                  <th scope="col">
                    <span className="sr-only">Remove</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                {drafts.map((draft) => (
                  <tr key={draft.key}>
                    <td>{field(draft, "name")}</td>
                    <td>{field(draft, "command")}</td>
                    <td>{field(draft, "teardownCommand")}</td>
                    <td>{field(draft, "url")}</td>
                    <td>
                      <IconButton
                        variant="ghost"
                        size="compact"
                        label={`Remove ${draft.name || "server"}`}
                        onClick={() => {
                          setDrafts((current) => current.filter((each) => each.key !== draft.key));
                        }}
                      >
                        <CloseIcon />
                      </IconButton>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {drafts.length === 0 && (
          <p className="text-[var(--text-muted)]">
            {view.repository.previewUnavailable ||
              "None yet. Start one from Design, or have an agent find them."}
          </p>
        )}
        <div className="repository-form-actions gap-2">
          <Button
            variant="solid"
            size="standard"
            type="submit"
            loading={save.isPending}
            disabled={save.isPending || unchanged}
          >
            Save servers
          </Button>
          <Button
            variant="outline"
            size="standard"
            iconLeft={<PlusIcon />}
            onClick={() => {
              setDrafts((current) => [...current, emptyDraft()]);
            }}
          >
            Add server
          </Button>
          <Button
            variant="outline"
            size="standard"
            iconLeft={<RefreshIcon />}
            title="An agent works out what this repository can run, in a new stream. You approve what it finds."
            loading={rediscover.isPending}
            disabled={rediscover.isPending}
            onClick={() => {
              rediscover.mutate(
                { type: "rediscover_preview_servers", repositoryId: view.repository.id },
                {
                  onSuccess: (outcome) => {
                    if (outcome.type === "session_started") onOpenStream(outcome.stream.id);
                  },
                },
              );
            }}
          >
            Rediscover
          </Button>
        </div>
        {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
        {rediscover.isError && <ErrorNotice error={apiErrorOf(rediscover.error)} />}
      </form>
    </SettingsGroup>
  );
}
