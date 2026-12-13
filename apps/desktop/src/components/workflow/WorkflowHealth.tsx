import type { SchedulerHealth } from "../../bindings/SchedulerHealth";
import { absoluteDate } from "../../lib/format";
import { Notice } from "../Notice";

/** When the scheduler last looked for due work, and how much is waiting. */
function schedulerSummary(health: SchedulerHealth): string {
  const checked =
    health.lastPassAt === null
      ? "Scheduler has not checked yet"
      : `Scheduler checked ${absoluteDate(health.lastPassAt)}`;
  return `${checked} · ${String(health.queued)} queued`;
}

export function WorkflowHealth({
  health,
  nextDueAt = null,
  reason = null,
}: {
  health: SchedulerHealth;
  nextDueAt?: number | null;
  reason?: string | null;
}) {
  return (
    <div className="workflow-health">
      {reason !== null && <Notice tone="warning">{reason}</Notice>}
      {health.lastError !== null && <Notice tone="danger">{health.lastError}</Notice>}
      <p className="text-[var(--text-muted)]">
        {schedulerSummary(health)}
        {nextDueAt !== null && ` · Next run ${absoluteDate(nextDueAt)}`}
      </p>
    </div>
  );
}
