import { ListboxOptions } from "@headlessui/react";
import type { KeyboardEvent, ReactNode, RefObject } from "react";

import { useTopLayerPopover } from "./useTopLayerPopover";

/** The open menu, drawn in the top layer so the column's scroller cannot clip it. */
export function PickerMenu({
  buttonRef,
  panelRef,
  open,
  onKeyDown,
  children,
}: {
  buttonRef: RefObject<HTMLButtonElement | null>;
  panelRef: RefObject<HTMLElement | null>;
  open: boolean;
  /** Keys the menu handles besides the listbox's own, while it has focus. */
  onKeyDown?: (event: KeyboardEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  useTopLayerPopover(buttonRef, panelRef, open);
  return (
    <ListboxOptions
      ref={panelRef}
      popover="manual"
      className="session-picker-menu"
      style={{ position: "fixed", margin: 0 }}
      onKeyDown={onKeyDown}
    >
      {children}
    </ListboxOptions>
  );
}
