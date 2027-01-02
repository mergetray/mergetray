import type { DeviceId } from "../bindings/DeviceId";
import { ChevronIcon, MergeTrayIcon } from "./Icons";
import { Menu, type MenuEntry } from "./Menu";

export interface RemoteMachineTarget {
  deviceId: DeviceId;
  name: string;
}

/**
 * New stream in MergeTray's orange, with its mark and shortcut: at the top of
 * the sidebar, and in Overview while the sidebar is hidden. When remote
 * computers are connected, a split menu beside it creates a stream directly on
 * another computer (or opens Quick stream).
 */
export function NewStreamButton({
  creating,
  onClick,
  onQuickStream,
  remoteMachines = [],
  className,
}: {
  creating: boolean;
  onClick: (deviceId?: DeviceId) => void;
  onQuickStream?: () => void;
  remoteMachines?: readonly RemoteMachineTarget[];
  className?: string;
}) {
  const main = (
    <button
      type="button"
      className={[
        "nav-item new-stream-button",
        remoteMachines.length === 0 ? (className ?? "") : "",
      ]
        .filter(Boolean)
        .join(" ")}
      title="New stream (⌘N)"
      disabled={creating}
      onClick={() => {
        onClick(undefined);
      }}
    >
      <MergeTrayIcon /> New stream
      <kbd className="nav-shortcut" aria-hidden="true">
        ⌘N
      </kbd>
    </button>
  );

  if (remoteMachines.length === 0) return main;

  const items: MenuEntry[] = [
    { type: "heading", label: "New stream on" },
    {
      label: "This Mac",
      onSelect: () => {
        onClick(undefined);
      },
    },
    ...remoteMachines.map((machine) => ({
      label: machine.name,
      onSelect: () => {
        onClick(machine.deviceId);
      },
    })),
    ...(onQuickStream === undefined
      ? []
      : [
          { type: "separator" as const },
          {
            label: "Quick stream…",
            description: "Choose repository and prompt (⌘⇧N)",
            onSelect: onQuickStream,
          },
        ]),
  ];

  return (
    <div className={["new-stream-split", className ?? ""].filter(Boolean).join(" ")}>
      {main}
      <Menu
        label="New stream on another computer"
        title="New stream on another computer"
        icon={<ChevronIcon className="size-3 rotate-90" />}
        variant="ghost"
        size="large"
        align="end"
        disabled={creating}
        buttonClassName="new-stream-menu-trigger"
        items={items}
      />
    </div>
  );
}
