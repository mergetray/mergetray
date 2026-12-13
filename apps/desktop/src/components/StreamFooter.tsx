import { Listbox, ListboxButton, ListboxOption } from "@headlessui/react";
import { useRef, type ReactNode } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useEnvironmentInspection } from "../api/queries";
import type { EnvironmentKind } from "../bindings/EnvironmentKind";
import type { StreamDetail } from "../bindings/StreamDetail";
import { repositoryLabel } from "../lib/repository";
import { HEALTH_BADGE } from "./EnvironmentCard";
import { ErrorNotice } from "./ErrorNotice";
import { BranchIcon, ChevronIcon, FolderIcon, TerminalIcon } from "./Icons";
import { PickerMenu } from "./PickerMenu";

const KIND_TITLE: Record<EnvironmentKind, string> = {
  worktree: "Worktree for this stream",
  local_checkout: "Working in your local checkout",
  existing_worktree: "Working in an existing worktree",
  standalone: "Working folder",
};

const NEW_WORKTREE = "worktree";
const LOCAL_CHECKOUT = "local";

interface StreamFooterProps {
  detail: StreamDetail;
  worktreeOpen: boolean;
  /** Opens the worktree details above the footer. */
  onShowWorktree: () => void;
  onShowTerminal: () => void;
  /** The terminal is docked above, so the footer doesn't offer it. */
  terminalOpen?: boolean;
}

/**
 * Where the stream's code lives, along the bottom of its sessions: the
 * repository, then where coding happens (a new worktree or the local
 * checkout until work starts; the branch and its changes after), and a way
 * to the terminal.
 */
export function StreamFooter({
  detail,
  onShowWorktree,
  worktreeOpen,
  onShowTerminal,
  terminalOpen = false,
}: StreamFooterProps) {
  const dispatch = useDispatch();
  const { stream } = detail.summary;
  const repository = detail.repository;
  const view = detail.environment;
  const inspection = useEnvironmentInspection(stream.id, view !== null).data ?? undefined;
  const repoLabel = repository === null ? "No repository" : repositoryLabel(repository.repository);
  // A stream made from an open pull request works on that PR's branch: where
  // git already has it checked out, or a new worktree. Not the local checkout,
  // which stays on whatever branch it's on.
  const prBranch =
    stream.origin === "pull_request_sync" && detail.pullRequest?.snapshot.state === "open"
      ? detail.pullRequest.snapshot
      : null;

  return (
    <>
      {dispatch.isError && (
        <div className="stream-footer-error">
          <ErrorNotice error={apiErrorOf(dispatch.error)} />
        </div>
      )}
      <footer className="stream-footer" aria-label="Repository and worktree">
        <span className="stream-footer-item stream-footer-repo" title="Repository">
          <FolderIcon />
          <span className="truncate">{repoLabel}</span>
        </span>
        {repository !== null && <span className="stream-footer-sep" aria-hidden />}
        {view !== null ? (
          <>
            <button
              type="button"
              className="stream-footer-item stream-footer-branch"
              title={`${KIND_TITLE[view.environment.kind]}: ${view.environment.path}`}
              aria-expanded={worktreeOpen}
              onClick={onShowWorktree}
            >
              <BranchIcon />
              <span className="truncate font-mono">{view.environment.branch}</span>
            </button>
            {view.health.state !== "ready" ? (
              <span className="stream-footer-item stream-footer-problem">
                {HEALTH_BADGE[view.health.state].label}
              </span>
            ) : inspection !== undefined && inspection.changedPaths !== null ? (
              inspection.changedPaths > 0 ? (
                <span className="stream-footer-item stream-footer-dirty">
                  <span className="stream-footer-dot" aria-hidden />
                  {inspection.changedPaths}
                  <span className="stream-footer-uncommitted">
                    {inspection.changedPaths === 1 ? " uncommitted file" : " uncommitted files"}
                  </span>
                </span>
              ) : (
                <span className="stream-footer-item">
                  Clean
                  {inspection.commitsAheadOfBase !== null &&
                    inspection.commitsAheadOfBase > 0 &&
                    ` · ${String(inspection.commitsAheadOfBase)} commit${inspection.commitsAheadOfBase === 1 ? "" : "s"}`}
                </span>
              )
            ) : null}
          </>
        ) : (
          repository !== null && (
            <FooterPicker
              label="Where coding sessions work"
              icon={<BranchIcon />}
              value={NEW_WORKTREE}
              text={prBranch ? `#${String(prBranch.number)}’s branch` : "New worktree"}
              {...(prBranch
                ? {
                    title: `Sessions work on ${prBranch.headBranch}: where it's already checked out, or in a new worktree`,
                  }
                : {})}
              disabled={dispatch.isPending || repository.health !== "ok"}
              options={
                prBranch
                  ? [{ value: NEW_WORKTREE, label: `#${String(prBranch.number)}’s branch` }]
                  : [
                      { value: NEW_WORKTREE, label: "New worktree" },
                      { value: LOCAL_CHECKOUT, label: "Local checkout" },
                    ]
              }
              onChange={(next) => {
                if (next === LOCAL_CHECKOUT)
                  dispatch.mutate({ type: "use_local_checkout", streamId: stream.id });
              }}
            />
          )
        )}
        {!terminalOpen && (
          <button
            type="button"
            className="stream-footer-terminal"
            title="Open the terminal in this stream's working folder"
            onClick={onShowTerminal}
          >
            <TerminalIcon />
            <span className="stream-footer-terminal-text">Terminal</span>
          </button>
        )}
      </footer>
    </>
  );
}

/** A quiet choice in the footer: an icon, the current value, and a chevron. */
function FooterPicker({
  label,
  title,
  icon,
  value,
  text,
  options,
  disabled,
  className,
  onChange,
}: {
  label: string;
  title?: string;
  icon: ReactNode;
  value: string;
  text: string;
  options: readonly { value: string; label: string }[];
  disabled: boolean;
  className?: string;
  onChange: (value: string) => void;
}) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLElement>(null);
  return (
    <Listbox value={value} onChange={onChange} disabled={disabled}>
      {({ open }) => (
        <>
          <ListboxButton
            ref={buttonRef}
            aria-label={label}
            title={title ?? label}
            className={`stream-footer-pick ${className ?? ""}`}
          >
            {icon}
            <span className="truncate">{text}</span>
            <ChevronIcon className="stream-footer-chevron" />
          </ListboxButton>
          <PickerMenu buttonRef={buttonRef} panelRef={panelRef} open={open}>
            {options.map((option) => (
              <ListboxOption
                key={option.value}
                value={option.value}
                className="session-picker-option"
              >
                {option.label}
              </ListboxOption>
            ))}
          </PickerMenu>
        </>
      )}
    </Listbox>
  );
}
