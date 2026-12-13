import type { StreamId } from "../bindings/StreamId";
import { Button } from "./Button";
import { Modal } from "./Modal";

interface ArchiveSubStream {
  id: StreamId;
  title: string;
}

interface ArchiveStreamDialogProps {
  open: boolean;
  streamTitle: string;
  subStreams: readonly ArchiveSubStream[];
  onCancel: () => void;
  onConfirm: () => void;
}

/** Confirms archiving a stream when doing so will also archive open sub-streams. */
export function ArchiveStreamDialog({
  open,
  streamTitle,
  subStreams,
  onCancel,
  onConfirm,
}: ArchiveStreamDialogProps) {
  const count = subStreams.length;
  return (
    <Modal
      open={open}
      onClose={onCancel}
      title="Archive with sub-streams?"
      footer={
        <>
          <Button variant="outline" onClick={onCancel}>
            Cancel
          </Button>
          <Button variant="solid" onClick={onConfirm}>
            Archive all
          </Button>
        </>
      }
    >
      <p className="m-0 text-[13px] text-[var(--text-muted)]">
        Archiving “{streamTitle}” will also archive {count}{" "}
        {count === 1 ? "open sub-stream" : "open sub-streams"}:
      </p>
      <ul className="m-0 list-disc space-y-1 pl-5 text-[13px]">
        {subStreams.map((subStream) => (
          <li key={subStream.id}>{subStream.title}</li>
        ))}
      </ul>
    </Modal>
  );
}
