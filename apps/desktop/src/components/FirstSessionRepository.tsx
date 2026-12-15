import { Popover, PopoverButton, PopoverPanel } from "@headlessui/react";
import { useRef, useState, type KeyboardEvent, type RefObject } from "react";

import { apiErrorOf } from "../api";
import { useRepositories, type useDispatch } from "../api/queries";
import type { Repository } from "../bindings/Repository";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { StreamDetail } from "../bindings/StreamDetail";
import {
  canChangeRepository,
  repositoryLabel,
  repositoryName,
  type RepositoryMove,
} from "../lib/repository";
import { ErrorNotice } from "./ErrorNotice";
import { CheckIcon, CloseIcon, FolderIcon, PlusIcon, SearchIcon } from "./Icons";
import { RegisterRepositoryDialog } from "./RegisterRepositoryDialog";
import { TextInput } from "./TextInput";
import { useTopLayerPopover } from "./useTopLayerPopover";

/**
 * The first session's heading, which names the repository the work starts in:
 * "What should we build in widgets?" The name opens a searchable list, so the
 * repository is chosen before the prompt rather than noticed after. Choosing
 * another also brings that repository's default workflow. Shown until the
 * stream has a session, worktree, or pull request; held still while the first
 * session `launching`. `dispatch` is the composer's move, so it can wait for
 * the move to land.
 */
export function FirstSessionRepository({
  detail,
  dispatch,
  launching = false,
}: {
  detail: StreamDetail;
  dispatch: ReturnType<typeof useDispatch>;
  launching?: boolean;
}) {
  const repositories = useRepositories();
  const [adding, setAdding] = useState(false);
  if (!canChangeRepository(detail) && !launching) return null;
  const { stream } = detail.summary;
  const all = (repositories.data ?? []).map(({ repository }) => repository);
  // While a move runs, name where it's going.
  const requested = repositoryMoveOf(dispatch).requested;
  const shownId = dispatch.isPending && requested !== undefined ? requested : stream.repositoryId;
  const shown =
    shownId === null
      ? null
      : (all.find((repository) => repository.id === shownId) ??
        detail.repository?.repository ??
        null);
  const move = (repositoryId: RepositoryId | null) => {
    dispatch.mutate({ type: "move_stream", streamId: stream.id, repositoryId });
  };
  const chooser = (
    <RepositoryChooser
      label={shown === null ? "without a repository" : repositoryName(shown)}
      title={shown === null ? "Choose a repository" : `${repositoryLabel(shown)} · Change`}
      currentId={shown?.id ?? null}
      repositories={all}
      disabled={launching || dispatch.isPending}
      onPick={move}
      onAdd={() => {
        setAdding(true);
      }}
    />
  );
  return (
    <>
      <h2 className="session-start-title session-start-question">
        {shown === null ? (
          <>What should we build {chooser}?</>
        ) : (
          <>What should we build in {chooser}?</>
        )}
      </h2>
      {dispatch.isError && (
        <div className="session-start-question-error">
          <ErrorNotice error={apiErrorOf(dispatch.error)} />
        </div>
      )}
      {adding && (
        <RegisterRepositoryDialog
          onClose={() => {
            setAdding(false);
          }}
          onRegistered={(id) => {
            setAdding(false);
            move(id);
          }}
        />
      )}
    </>
  );
}

/** Where the composer's repository move stands, for `waitingOnRepositoryMove`. */
export function repositoryMoveOf(dispatch: ReturnType<typeof useDispatch>): RepositoryMove {
  const action = dispatch.variables;
  return {
    pending: dispatch.isPending,
    failed: dispatch.isError,
    requested: action?.type === "move_stream" ? action.repositoryId : undefined,
  };
}

interface ChooserProps {
  label: string;
  title: string;
  currentId: RepositoryId | null;
  repositories: readonly Repository[];
  disabled: boolean;
  onPick: (repositoryId: RepositoryId | null) => void;
  onAdd: () => void;
}

/** The repository's name in the heading, and the list it opens. */
function RepositoryChooser({ label, title, disabled, ...list }: ChooserProps) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  return (
    <Popover as="span" className="repository-chooser">
      {({ open, close }) => (
        <>
          <PopoverButton
            ref={buttonRef}
            disabled={disabled}
            title={title}
            className="repository-chooser-button"
          >
            {label}
          </PopoverButton>
          <ChooserPanel
            buttonRef={buttonRef}
            panelRef={panelRef}
            open={open}
            close={close}
            {...list}
          />
        </>
      )}
    </Popover>
  );
}

function ChooserPanel({
  buttonRef,
  panelRef,
  open,
  close,
  ...list
}: Omit<ChooserProps, "label" | "title" | "disabled"> & {
  buttonRef: RefObject<HTMLButtonElement | null>;
  panelRef: RefObject<HTMLDivElement | null>;
  open: boolean;
  close: () => void;
}) {
  useTopLayerPopover(buttonRef, panelRef, open, "start", 320);
  return (
    <PopoverPanel
      ref={panelRef}
      popover="manual"
      className="repository-chooser-panel"
      style={{ position: "fixed", margin: 0 }}
    >
      <ChooserList close={close} {...list} />
    </PopoverPanel>
  );
}

/** Mounted while the panel is open, so each opening starts a fresh search. */
function ChooserList({
  currentId,
  repositories,
  onPick,
  onAdd,
  close,
}: Omit<ChooserProps, "label" | "title" | "disabled"> & { close: () => void }) {
  const [query, setQuery] = useState("");
  const term = query.trim().toLowerCase();
  const matches = repositories
    .filter(
      (repository) =>
        term === "" ||
        [repositoryLabel(repository), repository.clonePath].some((text) =>
          text.toLowerCase().includes(term),
        ),
    )
    .sort((a, b) => repositoryName(a).localeCompare(repositoryName(b)));
  const initial = Math.max(
    0,
    matches.findIndex((repository) => repository.id === currentId),
  );
  const [active, setActive] = useState(initial);
  const highlighted = Math.min(active, Math.max(matches.length - 1, 0));
  const pick = (repositoryId: RepositoryId | null) => {
    close();
    if (repositoryId !== currentId) onPick(repositoryId);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    if (matches.length === 0) return;
    const step = event.key === "ArrowDown" ? 1 : -1;
    setActive((highlighted + step + matches.length) % matches.length);
  };
  return (
    <>
      <div className="repository-chooser-search">
        <TextInput
          label="Search repositories"
          placeholder="Search repositories"
          variant="ghost"
          value={query}
          onChange={(next) => {
            setQuery(next);
            setActive(0);
          }}
          iconLeft={<SearchIcon />}
          noAutoCorrect
          autoFocus
          onKeyDown={onKeyDown}
          onSubmit={() => {
            const chosen = matches[highlighted];
            if (chosen) pick(chosen.id);
          }}
        />
      </div>
      <div className="repository-chooser-list" role="listbox" aria-label="Repositories">
        {matches.length === 0 ? (
          <p className="repository-chooser-empty">
            {repositories.length === 0 ? "No repositories yet." : "No repositories match."}
          </p>
        ) : (
          matches.map((repository, index) => {
            const name = repositoryName(repository);
            const label = repositoryLabel(repository);
            const current = repository.id === currentId;
            return (
              <div
                key={repository.id}
                role="option"
                tabIndex={-1}
                aria-selected={current}
                data-active={index === highlighted || undefined}
                className="repository-chooser-option"
                title={repository.clonePath}
                onMouseMove={() => {
                  if (index !== highlighted) setActive(index);
                }}
                onClick={() => {
                  pick(repository.id);
                }}
              >
                <FolderIcon className="repository-chooser-icon" />
                <span className="repository-chooser-name">{name}</span>
                {label !== name && <span className="repository-chooser-detail">{label}</span>}
                {current && <CheckIcon className="repository-chooser-check" />}
              </div>
            );
          })
        )}
      </div>
      <div className="repository-chooser-actions">
        <button
          type="button"
          className="repository-chooser-action"
          onClick={() => {
            close();
            onAdd();
          }}
        >
          <PlusIcon className="repository-chooser-icon" />
          Add repository…
        </button>
        {currentId !== null && (
          <button
            type="button"
            className="repository-chooser-action"
            onClick={() => {
              pick(null);
            }}
          >
            <CloseIcon className="repository-chooser-icon" />
            Don’t use a repository
          </button>
        )}
      </div>
    </>
  );
}
