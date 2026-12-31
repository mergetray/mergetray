import type { NotificationStatus } from "../bindings/NotificationStatus";

/** What fixes a notification problem: asking macOS, or the person in System Settings. */
export type NotificationFix = "ask" | "open_settings";

export interface NotificationProblem {
  message: string;
  fix: NotificationFix | null;
}

/** Why notifications won't show or sound, or `null` when macOS lets them. */
export function notificationProblem(
  status: NotificationStatus,
  soundWanted: boolean,
): NotificationProblem | null {
  switch (status.permission) {
    case "unavailable":
      return {
        message: status.lastError ?? "This build can't post notifications.",
        fix: null,
      };
    case "not_asked":
      return { message: "MergeTray hasn't asked macOS for permission yet.", fix: "ask" };
    case "denied":
      return {
        message: "macOS has notifications turned off for MergeTray.",
        fix: "open_settings",
      };
    case "quiet":
      return {
        message: "macOS delivers MergeTray's notifications quietly, without banners or sound.",
        fix: "open_settings",
      };
    case "allowed":
      break;
  }
  if (!status.banners) {
    return { message: "macOS is set to show no banners for MergeTray.", fix: "open_settings" };
  }
  if (soundWanted && !status.sounds) {
    return { message: "macOS has sounds turned off for MergeTray.", fix: "open_settings" };
  }
  if (status.lastError !== null) {
    return { message: status.lastError, fix: null };
  }
  return null;
}
