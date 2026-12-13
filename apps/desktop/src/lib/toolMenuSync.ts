/**
 * The app's native View menu follows the most recently mounted stream dock.
 * This lives apart from the dock's component module so that a hot reload of
 * the component, in development, doesn't make a second copy of the queue and
 * owners: two copies race, and an empty menu from the old one can land last.
 */
import { backend } from "../api";
import type { ToolMenuEntry } from "../api/backend";

export interface ToolMenuOwner {
  entries: ToolMenuEntry[];
  actions: Map<string, () => void>;
}

const toolMenuOwners: ToolMenuOwner[] = [];
let lastSentToolsMenu: string | null = null;
// The menu wanted next while an update is on its way. Updates go one at a
// time: separate requests to the app can arrive out of order, and an older
// one landing last would leave the menu wrong or disabled.
let wantedToolsMenu: ToolMenuEntry[] | null = null;
let sendingToolsMenu = false;

function sendToolsMenu() {
  if (sendingToolsMenu || wantedToolsMenu === null) return;
  const entries = wantedToolsMenu;
  wantedToolsMenu = null;
  const serialized = JSON.stringify(entries);
  if (lastSentToolsMenu === serialized) return;
  lastSentToolsMenu = serialized;
  sendingToolsMenu = true;
  void backend
    .setToolsMenu(entries)
    .catch(() => {
      // Try again with the next update.
      lastSentToolsMenu = null;
    })
    .finally(() => {
      sendingToolsMenu = false;
      sendToolsMenu();
    });
}
let toolMenuSubscription: { stopped: boolean; unlisten?: () => void } | null = null;

export function syncActiveToolMenu() {
  const active = toolMenuOwners[toolMenuOwners.length - 1];
  wantedToolsMenu = active?.entries ?? [];
  sendToolsMenu();
}

/** Makes `owner` the View menu's source until the returned cleanup runs. */
export function addToolMenuOwner(owner: ToolMenuOwner): () => void {
  toolMenuOwners.push(owner);
  if (toolMenuOwners.length === 1) {
    const subscription: { stopped: boolean; unlisten?: () => void } = { stopped: false };
    toolMenuSubscription = subscription;
    void backend
      .onToolMenu((id) => {
        toolMenuOwners[toolMenuOwners.length - 1]?.actions.get(id)?.();
      })
      .then((stop) => {
        if (subscription.stopped) stop();
        else subscription.unlisten = stop;
      });
  }
  syncActiveToolMenu();
  return () => {
    const index = toolMenuOwners.indexOf(owner);
    if (index !== -1) toolMenuOwners.splice(index, 1);
    if (toolMenuOwners.length === 0 && toolMenuSubscription) {
      toolMenuSubscription.stopped = true;
      toolMenuSubscription.unlisten?.();
      toolMenuSubscription = null;
    }
    syncActiveToolMenu();
  };
}
