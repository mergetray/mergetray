import { useId, useState } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useStreams } from "../api/queries";
import type { Stream } from "../bindings/Stream";
import { workTypesInUse } from "../lib/workType";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { ChevronIcon } from "./Icons";
import { TextInput } from "./TextInput";

/**
 * What the person calls this stream's kind of work, such as Epic or Issue.
 * A label only: it changes nothing about how the stream works.
 */
export function WorkType({ stream }: { stream: Stream }) {
  const [editing, setEditing] = useState(false);
  return (
    <span className="doc-prop">
      <span className="doc-prop-key">Type</span>
      {editing ? (
        <WorkTypeEditor
          stream={stream}
          onDone={() => {
            setEditing(false);
          }}
        />
      ) : (
        <span
          className={
            stream.workType === null
              ? "doc-prop-value doc-prop-button doc-prop-empty"
              : "doc-prop-value doc-prop-button"
          }
        >
          <Button
            variant="ghost"
            size="compact"
            title={stream.workType === null ? "Say what kind of work this is" : "Change type"}
            iconRight={<ChevronIcon className="size-3 rotate-90 text-[var(--text-muted)]" />}
            onClick={() => {
              setEditing(true);
            }}
          >
            {stream.workType ?? "None"}
          </Button>
        </span>
      )}
    </span>
  );
}

function WorkTypeEditor({ stream, onDone }: { stream: Stream; onDone: () => void }) {
  const dispatch = useDispatch();
  const streams = useStreams();
  const [draft, setDraft] = useState(stream.workType ?? "");
  const suggestions = useId();
  return (
    <form
      className="stream-work-type-editing"
      onSubmit={(event) => {
        event.preventDefault();
        dispatch.mutate(
          { type: "set_work_type", streamId: stream.id, workType: draft },
          { onSuccess: onDone },
        );
      }}
    >
      {/* One line: the type, then saving it. Errors go below. */}
      <div className="stream-work-type-line">
        <TextInput
          label="Type"
          size="compact"
          value={draft}
          autoFocus
          placeholder="Epic, Issue, Project…"
          list={suggestions}
          onChange={setDraft}
          onEscape={onDone}
        />
        <datalist id={suggestions}>
          {workTypesInUse(streams.data ?? []).map((workType) => (
            <option key={workType} value={workType} />
          ))}
        </datalist>
        <Button
          loading={dispatch.isPending}
          type="submit"
          variant="solid"
          size="compact"
          disabled={dispatch.isPending}
        >
          Save
        </Button>
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </form>
  );
}
