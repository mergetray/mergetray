import type { Snooze } from "../bindings/Snooze";
import type { SnoozeStatus } from "../bindings/SnoozeStatus";
import { absoluteDate } from "./format";

/** When a snooze ends, as "until …". */
function wakeText(snooze: Snooze): string {
  return snooze.wake.kind === "time"
    ? `until ${absoluteDate(snooze.wake.at)}`
    : "until new activity";
}

/** What defers a stream and where that comes from; null while nothing does. */
export function snoozeLabel(status: SnoozeStatus, streamId: string): string | null {
  const { effective, own } = status;
  if (effective !== null) {
    return effective.source.id === streamId
      ? `Snoozed ${wakeText(effective)}`
      : `Snoozed with ${effective.source.title} ${wakeText(effective)}`;
  }
  return own?.scope === "branch" ? `Sub-streams snoozed ${wakeText(own)}` : null;
}

/** When a snoozed stream wakes, for a list, naming an inherited snooze's source. */
export function wakesText(status: SnoozeStatus, streamId: string): string {
  const { effective } = status;
  if (effective === null) return "";
  const when =
    effective.wake.kind === "time" ? absoluteDate(effective.wake.at) : "With new activity";
  return effective.source.id === streamId ? when : `${when}, with ${effective.source.title}`;
}

/** The time a snooze wakes for sorting; open-ended snoozes sort last. */
export function timedWake(status: SnoozeStatus): number {
  return status.effective?.wake.kind === "time"
    ? status.effective.wake.at
    : Number.POSITIVE_INFINITY;
}
