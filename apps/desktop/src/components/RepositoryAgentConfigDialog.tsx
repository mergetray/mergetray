import { useState } from "react";
import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { Repository } from "../bindings/Repository";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { SessionProvider } from "../bindings/SessionProvider";
import { needsAgentConfigPrompt, repositoryLabel } from "../lib/repository";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";

export function RepositoryAgentConfigDialog({
  repository,
  onClose,
  onSaved,
  required = false,
}: {
  repository: Repository;
  onClose: () => void;
  onSaved: () => void;
  required?: boolean;
}) {
  const save = useDispatch();
  const saving =
    save.variables?.type === "set_repository_agent_config_trust" ? save.variables.trusted : null;
  const choose = (trusted: boolean) => {
    save.mutate(
      { type: "set_repository_agent_config_trust", repositoryId: repository.id, trusted },
      { onSuccess: onSaved },
    );
  };

  return (
    <Modal
      open
      busy={save.isPending}
      title="Trust this repository’s agent config?"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={save.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant={required ? "solid" : "outline"}
            size="large"
            disabled={save.isPending}
            loading={save.isPending && saving === true}
            onClick={() => {
              choose(true);
            }}
          >
            Trust repository
          </Button>
          {!required && (
            <Button
              variant="solid"
              size="large"
              disabled={save.isPending}
              loading={save.isPending && saving === false}
              onClick={() => {
                choose(false);
              }}
            >
              Skip project config
            </Button>
          )}
        </>
      }
    >
      <p>
        Trusting <strong>{repositoryLabel(repository)}</strong> lets agents load its settings and
        run hooks, extensions, and MCP servers in any of its worktrees.
      </p>
      {required && <p>Antigravity requires this choice to start in the worktree.</p>}
      <p>You can change this choice in Settings → Repositories.</p>
      {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
    </Modal>
  );
}

export function useRepositoryAgentConfigPrompt() {
  const [pending, setPending] = useState<{
    repository: Repository;
    start: () => void;
    required: boolean;
  } | null>(null);
  return {
    request(view: RepositoryView | null | undefined, provider: SessionProvider, start: () => void) {
      if (view !== null && view !== undefined && needsAgentConfigPrompt(view, provider)) {
        setPending({
          repository: view.repository,
          start,
          required: provider === "antigravity",
        });
      } else {
        start();
      }
    },
    dialog: pending && (
      <RepositoryAgentConfigDialog
        key={pending.repository.id}
        repository={pending.repository}
        required={pending.required}
        onClose={() => {
          setPending(null);
        }}
        onSaved={() => {
          setPending(null);
          pending.start();
        }}
      />
    ),
  };
}
