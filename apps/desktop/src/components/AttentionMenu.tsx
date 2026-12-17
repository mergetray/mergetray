import type { AttentionChange } from "../bindings/AttentionChange";
import type { SnoozeScope } from "../bindings/SnoozeScope";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { useSettings } from "../api/queries";
import { useState } from "react";

import { hoursFromNow, morningAfter, nextMonday } from "../lib/format";
import { snoozeLabel } from "../lib/snooze";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import { Button } from "./Button";
import { IconButton } from "./IconButton";
import { ArchiveIcon, SnoozeIcon } from "./Icons";
import { Menu, type MenuEntry } from "./Menu";
import { Modal } from "./Modal";
import { Select } from "./Select";
import { TextInput } from "./TextInput";

interface AttentionMenuProps {
  summary: StreamSummary;
  onChange: (change: AttentionChange) => void;
  /** Wakes the stream an inherited snooze comes from, and its branch. */
  onWakeSource: (streamId: StreamId) => void;
  /**
   * Offers snoozing the streams under this one too, named for what they are,
   * when this stream has open descendants.
   */
  branchLabel: string | null;
  disabled: boolean;
  /**
   * Offers snoozing with a note to yourself, written in the same step: the
   * stream's current note to start from, and what to do with the result.
   */
  note?: { text: string; onSnooze: (note: string, change: AttentionChange) => void };
  /** False hides Archive: a new stream left empty is discarded instead. */
  archivable?: boolean;
  /** Archives the stream and its open sub-streams. */
  onArchive: () => void;
}

/** The snooze durations offered everywhere, ending with an open-ended wake. */
export function snoozeChoices(
  morningHour: number,
  openEndedLabel: string,
): { label: string; until: () => number | null }[] {
  return [
    ...[1, 3].map((hours) => ({
      label: `For ${hours} ${hours === 1 ? "hour" : "hours"}`,
      until: () => hoursFromNow(hours),
    })),
    { label: "Until tomorrow morning", until: () => morningAfter(1, morningHour) },
    { label: "Until next week", until: () => nextMonday(morningHour) },
    { label: openEndedLabel, until: () => null },
  ];
}

/** The snooze durations as menu items. */
export function snoozeItems(
  morningHour: number,
  onSnooze: (until: number | null) => void,
  openEndedLabel: string,
): MenuEntry[] {
  return snoozeChoices(morningHour, openEndedLabel).map((choice) => ({
    label: choice.label,
    onSelect: () => {
      onSnooze(choice.until());
    },
  }));
}

/** Snooze and Archive for an open stream; Reactivate for an archived one. */
export function AttentionMenu({
  summary,
  onChange,
  onWakeSource,
  branchLabel,
  disabled,
  note,
  archivable = true,
  onArchive,
}: AttentionMenuProps) {
  const settings = useSettings();
  const [noting, setNoting] = useState(false);
  const { stream } = summary;
  const morningHour = settings.data?.snoozeMorningHour ?? 8;

  // As it is now: a snooze that has ended (or that activity woke) isn't one.
  const { snooze } = summary.status;
  const snoozeNote = snoozeLabel(snooze, stream.id);
  const source = snooze.effective?.source ?? null;
  const inherited = source !== null && source.id !== stream.id;

  // Done: the only thing to do is bring it back.
  if (stream.attention === "done") {
    return (
      <Button
        variant="ghost"
        size="standard"
        disabled={disabled}
        onClick={() => {
          onChange({ state: "active" });
        }}
      >
        Reactivate
      </Button>
    );
  }

  const snoozeFor = (scope: SnoozeScope | null) => (until: number | null) => {
    onChange({ state: "snoozed", until, scope });
  };
  const items: MenuEntry[] = [
    ...(inherited
      ? [
          {
            label: "Wake this stream",
            onSelect: () => {
              onChange({ state: "active" });
            },
          },
          {
            label: `Wake ${source.title}`,
            onSelect: () => {
              onWakeSource(source.id);
            },
          },
          { type: "separator" as const },
        ]
      : snooze.effective !== null || snooze.own !== null
        ? [
            {
              label: snooze.effective === null ? "Wake sub-streams" : "Wake now",
              onSelect: () => {
                onChange({ state: "active" });
              },
            },
            { type: "separator" as const },
          ]
        : []),
    ...(branchLabel === null
      ? snoozeItems(morningHour, snoozeFor(null), "Until new activity")
      : [
          { type: "heading" as const, label: "Snooze" },
          ...snoozeItems(morningHour, snoozeFor("stream"), "Until new activity"),
          { type: "heading" as const, label: branchLabel },
          ...snoozeItems(morningHour, snoozeFor("branch"), "Until new activity"),
        ]),
    ...(note === undefined
      ? []
      : [
          { type: "separator" as const },
          {
            label: "Snooze with a note…",
            onSelect: () => {
              setNoting(true);
            },
          },
        ]),
  ];

  return (
    <div className="attention-controls">
      {summary.status.involvement === "yours" && (
        <Menu
          align="end"
          disabled={disabled}
          items={items}
          variant="ghost"
          icon={<SnoozeIcon />}
          label={snoozeNote ?? "Snooze"}
          title={snoozeNote ?? "Snooze"}
        />
      )}
      {archivable && !WEBSITE_DEMO && (
        <span className="attention-archive">
          <Button
            variant="outline"
            size="standard"
            iconLeft={<ArchiveIcon />}
            disabled={disabled}
            onClick={onArchive}
          >
            Archive
          </Button>
        </span>
      )}
      {archivable && WEBSITE_DEMO && (
        <IconButton
          size="standard"
          label="Archive"
          title="Archive"
          disabled={disabled}
          onClick={onArchive}
        >
          <ArchiveIcon />
        </IconButton>
      )}
      {noting && note !== undefined && (
        <SnoozeNoteDialog
          note={note.text}
          morningHour={morningHour}
          onClose={() => {
            setNoting(false);
          }}
          onSnooze={(text, until) => {
            setNoting(false);
            note.onSnooze(text, { state: "snoozed", until, scope: null });
          }}
        />
      )}
    </div>
  );
}

/** Snooze and leave yourself a note in one step, such as why it can wait. */
function SnoozeNoteDialog({
  note,
  morningHour,
  onClose,
  onSnooze,
}: {
  note: string;
  morningHour: number;
  onClose: () => void;
  onSnooze: (note: string, until: number | null) => void;
}) {
  const [draft, setDraft] = useState(note);
  const choices = snoozeChoices(morningHour, "Until new activity");
  const [choice, setChoice] = useState("Until tomorrow morning");
  const submit = () => {
    const picked = choices.find((item) => item.label === choice);
    onSnooze(draft, picked === undefined ? null : picked.until());
  };
  return (
    <Modal
      open
      title="Snooze with a note"
      description="A reminder to yourself. It shows on the stream until you clear it."
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="solid" size="large" onClick={submit}>
            Snooze
          </Button>
        </>
      }
    >
      <form
        className="stack"
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <TextInput
          label="Note"
          value={draft}
          autoFocus
          fill
          placeholder="Friday afternoon; merge it Monday"
          onChange={setDraft}
          onSubmit={submit}
        />
        <Select
          size="large"
          label="Snooze"
          value={choice}
          onChange={setChoice}
          options={choices.map(({ label }) => ({ value: label, label }))}
        />
      </form>
    </Modal>
  );
}
