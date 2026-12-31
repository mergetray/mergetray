import { createContext, useContext } from "react";

/**
 * Whether the dock panel around a component is on screen. Some panels, such as
 * Design, stay mounted while another tab is in front, so anything that would
 * take over the window, like a dialog, waits until this is true. Outside a dock
 * panel it's always true.
 */
export const PanelVisible = createContext(true);

export function usePanelVisible(): boolean {
  return useContext(PanelVisible);
}
