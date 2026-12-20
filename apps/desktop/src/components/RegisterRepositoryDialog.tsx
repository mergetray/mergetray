import { DescriptionList } from "./DescriptionList";
import { BoxFootnote, Box } from "./Box";
import { useMutation } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { apiErrorOf, backend } from "../api";
import { useDispatch } from "../api/queries";
import type { RepositoryId } from "../bindings/RepositoryId";
import { repositoryFolderName } from "../lib/repository";
import { Modal } from "./Modal";
import { Button } from "./Button";
import { TextInput } from "./TextInput";
import { ErrorNotice } from "./ErrorNotice";
import { BranchIcon, FolderIcon } from "./Icons";

interface RegisterRepositoryDialogProps {
  initialPath?: string;
  onClose: () => void;
  onRegistered: (id: RepositoryId) => void;
}

export function RegisterRepositoryDialog({
  initialPath,
  onClose,
  onRegistered,
}: RegisterRepositoryDialogProps) {
  const [path, setPath] = useState(initialPath ?? "");
  const inspect = useMutation({ mutationFn: (value: string) => backend.inspectRepository(value) });
  const dispatch = useDispatch();
  const { mutate: runInspect } = inspect;
  const initialInspected = useRef(false);

  useEffect(() => {
    if (initialInspected.current) return;
    initialInspected.current = true;
    if (initialPath !== undefined && initialPath.trim() !== "") {
      runInspect(initialPath);
    }
  }, [initialPath, runInspect]);

  const inspectPath = (value: string) => {
    setPath(value);
    dispatch.reset();
    if (value.trim() !== "") inspect.mutate(value);
  };

  const choose = useMutation({
    mutationFn: () => backend.pickFolder(),
    onSuccess: (selected) => {
      if (selected !== null) inspectPath(selected);
    },
  });

  const inspection = inspect.data;
  const register = () => {
    if (!inspection) return;
    dispatch.mutate(
      { type: "register_repository", path: inspection.path },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "repository_registered") onRegistered(outcome.repository.id);
        },
      },
    );
  };

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title="Add a repository"
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" disabled={dispatch.isPending} onClick={onClose}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            variant="solid"
            size="large"
            disabled={inspection?.existingRepositoryId !== null || dispatch.isPending}
            onClick={register}
          >
            Add repository
          </Button>
        </>
      }
    >
      <p className="text-[var(--text-muted)]">
        Choose an existing Git repository. A remote is optional. Streams create new worktrees from
        its default branch.
      </p>
      <div className="row">
        <TextInput
          className="grow"
          mono
          autoFocus={initialPath === undefined}
          label="Repository folder"
          placeholder="/Users/you/code/repo"
          value={path}
          onChange={(value) => {
            setPath(value);
            inspect.reset();
          }}
          onSubmit={() => {
            inspectPath(path);
          }}
        />
        <Button
          variant="outline"
          size="large"
          iconLeft={<FolderIcon />}
          loading={choose.isPending}
          onClick={() => {
            choose.mutate();
          }}
        >
          Choose…
        </Button>
        {!inspection && !inspect.isPending && path.trim() !== "" && (
          <Button
            variant="outline"
            size="large"
            onClick={() => {
              inspectPath(path);
            }}
          >
            Check
          </Button>
        )}
      </div>

      {inspect.isPending && <p className="text-[var(--text-muted)]">Reading the repository…</p>}
      {choose.isError && <ErrorNotice error={apiErrorOf(choose.error)} />}
      {inspect.isError && <ErrorNotice error={apiErrorOf(inspect.error)} />}
      {inspection && (
        <Box>
          <DescriptionList density="compact">
            <dt>Repository</dt>
            <dd>
              {inspection.repo ? (
                <strong>{`${inspection.repo.owner}/${inspection.repo.name}`}</strong>
              ) : (
                <>
                  <strong>{repositoryFolderName(inspection.path)}</strong>{" "}
                  <span className="text-[var(--text-muted)]">
                    ({inspection.hasOriginRemote ? "non-GitHub remote" : "no origin remote"})
                  </span>
                </>
              )}
            </dd>
            <dt>Default branch</dt>
            <dd>
              <BranchIcon /> {inspection.defaultBranch}{" "}
              <span className="text-[var(--text-muted)]">
                (
                {inspection.defaultBranchSource === "origin_head"
                  ? "from origin/HEAD"
                  : inspection.defaultBranchSource === "github"
                    ? "from GitHub"
                    : "from local HEAD"}
                )
              </span>
            </dd>
            <dt>Folder</dt>
            <dd className="mono">{inspection.path}</dd>
          </DescriptionList>
          {inspection.existingRepositoryId !== null && (
            <BoxFootnote>This repository is already added.</BoxFootnote>
          )}
        </Box>
      )}
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
