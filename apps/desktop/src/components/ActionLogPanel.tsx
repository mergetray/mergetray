import { useMemo } from "react";
import { apiErrorOf } from "../api";
import { useActionLog, useLocalStreams } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import { ErrorNotice } from "./ErrorNotice";
import { ActionList } from "./StreamView";

export function ActionLogPanel({ onSelectStream }: { onSelectStream: (id: StreamId) => void }) {
  const log = useActionLog();
  const streams = useLocalStreams();
  const streamTitles = useMemo(
    () => new Map((streams.data ?? []).map(({ stream }) => [stream.id, stream.title])),
    [streams.data],
  );
  return (
    <div className="settings-panel">
      <p className="text-[var(--text-muted)]">
        Recorded actions, including failures. Select a row to inspect its details.
      </p>
      {log.isError && <ErrorNotice error={apiErrorOf(log.error)} />}
      {log.data && (
        <ActionList
          actions={log.data}
          streamTitles={streamTitles}
          onSelectStream={onSelectStream}
          empty="No actions yet."
        />
      )}
    </div>
  );
}
