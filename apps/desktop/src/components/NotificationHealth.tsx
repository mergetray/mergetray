import { apiErrorOf } from "../api";
import {
  useNotificationStatus,
  useOpenNotificationSettings,
  useRequestNotificationPermission,
  useSendTestNotification,
} from "../api/queries";
import { notificationProblem } from "../lib/notificationHealth";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Notice } from "./Notice";

/** Whether macOS will show MergeTray's notifications, how to fix it, and a test. */
export function NotificationHealth({ soundWanted }: { soundWanted: boolean }) {
  const status = useNotificationStatus();
  const ask = useRequestNotificationPermission();
  const test = useSendTestNotification();
  const openSettings = useOpenNotificationSettings();
  const problem = status.data ? notificationProblem(status.data, soundWanted) : null;

  return (
    <div className="flex flex-col items-start gap-2">
      {status.isError && <ErrorNotice error={apiErrorOf(status.error)} />}
      {problem && (
        <Notice
          size="compact"
          action={
            problem.fix === "ask"
              ? {
                  label: "Allow notifications",
                  size: "compact",
                  disabled: ask.isPending,
                  onClick: () => {
                    ask.mutate();
                  },
                }
              : problem.fix === "open_settings"
                ? {
                    label: "Open System Settings",
                    size: "compact",
                    onClick: () => {
                      openSettings.mutate();
                    },
                  }
                : undefined
          }
        >
          <p>{problem.message}</p>
        </Notice>
      )}
      {openSettings.isError && <ErrorNotice error={apiErrorOf(openSettings.error)} />}
      <Button
        size="compact"
        disabled={test.isPending}
        onClick={() => {
          test.mutate();
        }}
      >
        Send a test notification
      </Button>
      {test.isSuccess && (
        <p className="text-[var(--text-muted)]">
          Sent. No banner? Check Focus and System Settings → Notifications.
        </p>
      )}
      {test.isError && <ErrorNotice error={apiErrorOf(test.error)} />}
      {status.data?.logPath && (
        <p className="text-[var(--text-muted)]">
          Failures are logged to <span className="select-text">{status.data.logPath}</span>.
        </p>
      )}
    </div>
  );
}
