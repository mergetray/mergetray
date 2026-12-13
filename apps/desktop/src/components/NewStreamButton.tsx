import { MergeTrayIcon } from "./Icons";

/**
 * New stream in MergeTray's orange, with its mark and shortcut: at the top of
 * the sidebar, and in Overview while the sidebar is hidden.
 */
export function NewStreamButton({
  creating,
  onClick,
  className,
}: {
  creating: boolean;
  onClick: () => void;
  className?: string;
}) {
  return (
    <button
      type="button"
      className={["nav-item new-stream-button", className ?? ""].filter(Boolean).join(" ")}
      title="New stream (⌘N)"
      disabled={creating}
      onClick={onClick}
    >
      <MergeTrayIcon /> New stream
      <kbd className="nav-shortcut" aria-hidden="true">
        ⌘N
      </kbd>
    </button>
  );
}
