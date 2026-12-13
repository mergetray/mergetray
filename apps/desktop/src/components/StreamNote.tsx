import { useState } from "react";

import { IconButton } from "./IconButton";
import { apiErrorOf } from "../api";
import { useDispatch } from "../api/queries";
import type { Stream } from "../bindings/Stream";
import { absoluteDate, relativeTime } from "../lib/format";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { CheckIcon, NoteIcon, PencilIcon } from "./Icons";
import { TextInput } from "./TextInput";

interface StreamNoteProps {
  stream: Stream;
  editing: boolean;
  onEditingChange: (editing: boolean) => void;
}

/**
 * The stream's note: one reminder from you to yourself, such as why you
 * snoozed it. Shown under the header until you clear it.
 */
export function StreamNote({ stream, editing, onEditingChange }: StreamNoteProps) {
  const dispatch = useDispatch();
  const { note } = stream;

  if (editing) {
    return (
      <NoteEditor
        stream={stream}
        onDone={() => {
          onEditingChange(false);
        }}
      />
    );
  }
  if (note === null) return null;
  return (
    <div className="stream-note">
      <NoteIcon className="stream-note-icon" />
      <div className="stream-note-body">
        <p className="stream-note-text">
          {note.text}{" "}
          <span className="text-[var(--text-muted)]" title={absoluteDate(note.writtenAt)}>
            · {relativeTime(note.writtenAt)}
          </span>
        </p>
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      </div>
      <IconButton
        size="compact"
        title="Edit note"
        label="Edit note"
        onClick={() => {
          onEditingChange(true);
        }}
      >
        <PencilIcon />
      </IconButton>
      <IconButton
        loading={dispatch.isPending && dispatch.variables.type === "set_note"}
        size="compact"
        title="Clear note"
        label="Clear note"
        disabled={dispatch.isPending}
        onClick={() => {
          dispatch.mutate({ type: "set_note", streamId: stream.id, text: "" });
        }}
      >
        <CheckIcon />
      </IconButton>
    </div>
  );
}

function NoteEditor({ stream, onDone }: { stream: Stream; onDone: () => void }) {
  const dispatch = useDispatch();
  const [draft, setDraft] = useState(stream.note?.text ?? "");
  return (
    <form
      className="stream-note"
      onSubmit={(event) => {
        event.preventDefault();
        dispatch.mutate(
          { type: "set_note", streamId: stream.id, text: draft },
          { onSuccess: onDone },
        );
      }}
    >
      <NoteIcon className="stream-note-icon" />
      <div className="stream-note-body stack">
        {/* One line: the note, then saving or cancelling it. */}
        <div className="stream-note-line">
          <div className="stream-note-field">
            <TextInput
              label="Note"
              value={draft}
              autoFocus
              placeholder="Snoozed because it's Friday afternoon; merge it Monday"
              onChange={setDraft}
              onEscape={onDone}
            />
          </div>
          <Button variant="outline" size="large" onClick={onDone}>
            Cancel
          </Button>
          <Button
            loading={dispatch.isPending}
            type="submit"
            variant="solid"
            size="large"
            disabled={dispatch.isPending}
          >
            Save note
          </Button>
        </div>
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      </div>
    </form>
  );
}
