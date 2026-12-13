import { apiErrorOf } from "../api";
import { useRunningTerminals } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import { relativeTime } from "../lib/format";
import { rememberTab } from "../lib/streamTabs";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";

export function RunningTerminalsPanel({
  onSelectStream,
}: {
  onSelectStream: (id: StreamId) => void;
}) {
  const query = useRunningTerminals();

  return (
    <div className="settings-panel">
      <div className="stream-header">
        <p className="grow text-[var(--text-muted)]">Running shell terminals across streams.</p>
        <Button
          variant="outline"
          size="standard"
          disabled={query.isFetching}
          onClick={() => void query.refetch()}
        >
          {query.isFetching ? "Checking…" : "Check again"}
        </Button>
      </div>
      {query.isError && <ErrorNotice error={apiErrorOf(query.error)} />}
      {query.data?.length === 0 && (
        <p className="text-[var(--text-muted)]">No running terminals.</p>
      )}
      <ul className="worktree-list">
        {query.data?.map(({ terminal, streamTitle }) => (
          <li key={terminal.id} className="worktree-row">
            <div>
              <strong>{streamTitle}</strong>
              <p className="text-[var(--text-muted)]">
                {terminal.cwd} · Started {relativeTime(terminal.startedAt)}
              </p>
            </div>
            <Button
              variant="outline"
              size="compact"
              onClick={() => {
                rememberTab(terminal.streamId, "terminal");
                onSelectStream(terminal.streamId);
              }}
            >
              Open terminal
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}
