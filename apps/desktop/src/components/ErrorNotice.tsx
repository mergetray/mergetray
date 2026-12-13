import type { ApiError } from "../bindings/ApiError";
import { Notice } from "./Notice";

interface ErrorNoticeProps {
  error: ApiError;
  action?: { label: string; onClick: () => void };
}

/** Shows an error as the core reported it, with raw tool output available on request. */
export function ErrorNotice({ error, action }: ErrorNoticeProps) {
  return (
    <Notice
      tone="danger"
      detail={error.detail ?? undefined}
      action={action && { ...action, size: "compact" }}
    >
      <p>{error.message}</p>
    </Notice>
  );
}
