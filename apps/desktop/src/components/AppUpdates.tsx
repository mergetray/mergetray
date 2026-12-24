import type { UpdateInfo } from "../bindings/UpdateInfo";
import { useState, type ReactNode } from "react";
import { apiErrorOf } from "../api";
import { useAppUpdateStatus, useDispatch } from "../api/queries";
import type { UpdatePhase } from "../bindings/UpdatePhase";
import { SettingsGroup } from "./SettingsGroup";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Prose } from "./Prose";
import { updateNotesSince } from "../lib/updateNotes";
import { Modal } from "./Modal";

const labels: Record<UpdatePhase, string> = {
  idle: "Check for a newer version.",
  checking: "Checking for updates…",
  available: "An update is available.",
  up_to_date: "You’re up to date.",
  downloading: "Downloading and verifying update…",
  installing: "Installing update…",
  restarting: "Restarting MergeTray…",
  failed: "Update did not complete.",
};

function inProgress(phase: UpdatePhase | undefined) {
  return (
    phase === "checking" ||
    phase === "downloading" ||
    phase === "installing" ||
    phase === "restarting"
  );
}

interface AppUpdatesProps {
  compact?: boolean;
  /** Settings shown under the installed version. */
  children?: ReactNode;
}

export function AppUpdates({ compact = false, children }: AppUpdatesProps) {
  const action = useDispatch();
  const [confirm, setConfirm] = useState<UpdateInfo | null>(null);
  const query = useAppUpdateStatus((query) => {
    if (action.isPending || inProgress(query.state.data?.phase)) return 500;
    if (confirm !== null) return 1000;
    if (compact) return 60_000;
    // Idle only until the next background check, such as after changing channel.
    return query.state.data?.configured && query.state.data.phase === "idle" ? 2000 : false;
  });
  const status = query.data;
  const busy = action.isPending || inProgress(status?.phase);
  const update = status?.update;
  const dialogBusy = busy && status?.phase !== "checking";

  return (
    <>
      {compact ? (
        update && (
          <Button
            className="w-full"
            disabled={dialogBusy}
            onClick={() => {
              setConfirm(update);
            }}
          >
            Update available…
          </Button>
        )
      ) : (
        <SettingsGroup
          id="app-updates-heading"
          title="App updates"
          description="Your version, and new ones."
        >
          {query.isError && <ErrorNotice error={apiErrorOf(query.error)} />}
          {status?.currentVersion && <p>Version {status.currentVersion}</p>}
          {children}
          {status && (
            <>
              <p role="status">
                {status.configured
                  ? labels[status.phase]
                  : "App updates are not configured for this build."}
              </p>
              {status.phase === "downloading" && (
                <progress
                  className="app-update-progress"
                  aria-label="Update download"
                  {...(status.totalBytes === null
                    ? {}
                    : { value: status.downloadedBytes, max: status.totalBytes })}
                />
              )}
              {action.isError ? (
                <ErrorNotice error={apiErrorOf(action.error)} />
              ) : status.error ? (
                <p role="alert">{status.error}</p>
              ) : null}
              {update && (
                <>
                  <p>Available version: {update.version}</p>
                  {update.notes && (
                    <Prose text={updateNotesSince(update.notes, status.currentVersion)} />
                  )}
                </>
              )}
              <div className="flex gap-2">
                <Button
                  loading={action.isPending && action.variables.type === "check_for_updates"}
                  disabled={busy || !status.configured}
                  onClick={() => {
                    action.mutate({ type: "check_for_updates" });
                  }}
                >
                  Check for updates
                </Button>
                {update && (
                  <Button
                    disabled={busy}
                    onClick={() => {
                      setConfirm(update);
                    }}
                  >
                    Update…
                  </Button>
                )}
              </div>
            </>
          )}
        </SettingsGroup>
      )}
      <Modal
        open={confirm !== null}
        title="Update and restart?"
        busy={dialogBusy}
        onClose={() => {
          setConfirm(null);
        }}
        footer={
          <>
            <Button
              disabled={dialogBusy}
              onClick={() => {
                setConfirm(null);
              }}
            >
              Cancel
            </Button>
            <Button
              loading={action.isPending && action.variables.type === "update_and_restart"}
              variant="solid"
              className="button-primary"
              disabled={busy || confirm === null}
              onClick={() => {
                if (confirm === null) return;
                action.mutate(
                  { type: "update_and_restart", version: confirm.version },
                  {
                    onError: () => {
                      void query.refetch().then((refreshed) => {
                        setConfirm(refreshed.data?.update ?? null);
                      });
                    },
                    onSuccess: () => {
                      setConfirm(null);
                    },
                  },
                );
              }}
            >
              Update and restart
            </Button>
          </>
        }
      >
        {status && (
          <p role="status">
            {status.runningTerminals} running terminals, {status.runningStreams} running streams.
            Applying the update will interrupt any running tasks.
          </p>
        )}
        <p>Upgrading to version {confirm?.version}</p>
        {confirm?.notes && (
          <section
            aria-label="Release notes"
            tabIndex={0}
            className="max-h-[45vh] shrink-0 overflow-y-auto rounded-lg border border-[var(--border)] bg-[var(--surface-muted)] p-4"
          >
            <Prose text={updateNotesSince(confirm.notes, status?.currentVersion ?? null)} />
          </section>
        )}
        <p>New actions and automation admission pause during replacement.</p>
        {busy && status && <p role="status">{labels[status.phase]}</p>}
        {status?.phase === "downloading" && (
          <progress
            className="app-update-progress"
            aria-label="Update download"
            {...(status.totalBytes === null
              ? {}
              : { value: status.downloadedBytes, max: status.totalBytes })}
          />
        )}
        {action.isError && <ErrorNotice error={apiErrorOf(action.error)} />}
      </Modal>
    </>
  );
}
