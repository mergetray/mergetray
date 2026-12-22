import { useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Modal } from "./Modal";
import { TextInput } from "./TextInput";

/** Streams that can hold `moving`: on the same machine, not one of them and not inside one of them. */
function candidateParents(streams: StreamSummary[], moving: ReadonlySet<StreamId>) {
  const movingDevices = new Set(
    streams.filter((s) => moving.has(s.stream.id)).map((s) => s.deviceId),
  );
  if (movingDevices.size > 1) return [];
  const [targetDevice] = movingDevices;
  const parentOf = new Map(streams.map((s) => [s.stream.id, s.stream.parentId]));
  const insideMoving = (id: StreamId) => {
    let cursor: StreamId | null = id;
    for (let steps = 0; cursor !== null && steps < streams.length + 1; steps += 1) {
      if (moving.has(cursor)) return true;
      cursor = parentOf.get(cursor) ?? null;
    }
    return false;
  };
  return streams.filter(
    (s) =>
      s.effectiveAttention !== "done" &&
      (targetDevice === undefined || s.deviceId === targetDevice) &&
      !insideMoving(s.stream.id),
  );
}

/** Makes the chosen streams sub-streams of one other stream. */
export function SubStreamsDialog({
  streams,
  moving,
  onClose,
}: {
  streams: StreamSummary[];
  moving: ReadonlySet<StreamId>;
  onClose: () => void;
}) {
  const [filter, setFilter] = useState("");
  const [parent, setParent] = useState<StreamId | null>(null);
  const dispatch = useDispatch();
  const needle = filter.trim().toLowerCase();
  const options = candidateParents(streams, moving).filter((s) =>
    s.stream.title.toLowerCase().includes(needle),
  );
  const count = moving.size;

  const assign = () => {
    if (parent === null) return;
    dispatch.mutate(
      { type: "set_parent", streamIds: [...moving], parentId: parent },
      { onSuccess: onClose },
    );
  };

  return (
    <Modal
      open
      busy={dispatch.isPending}
      title={`Make ${String(count)} ${count === 1 ? "stream a sub-stream" : "streams sub-streams"} of…`}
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
            disabled={parent === null || dispatch.isPending}
            onClick={assign}
          >
            {dispatch.isPending ? "Moving…" : "Make sub-streams"}
          </Button>
        </>
      }
    >
      <TextInput label="Find a stream" value={filter} onChange={setFilter} autoFocus />
      <ul className="parent-picker" role="listbox" aria-label="Parent stream">
        {options.length === 0 ? (
          <li className="text-[var(--text-muted)]">No other stream can hold these.</li>
        ) : (
          options.map((option) => (
            <li key={option.stream.id}>
              <button
                type="button"
                role="option"
                aria-selected={parent === option.stream.id}
                className={
                  parent === option.stream.id
                    ? "parent-option parent-option-selected"
                    : "parent-option"
                }
                onClick={() => {
                  setParent(option.stream.id);
                }}
              >
                <span className="truncate">{option.stream.title}</span>
              </button>
            </li>
          ))
        )}
      </ul>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </Modal>
  );
}
