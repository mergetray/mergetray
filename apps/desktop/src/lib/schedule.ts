import type { Schedule } from "../bindings/Schedule";
import type { Weekday } from "../bindings/Weekday";

export const WEEKDAYS: readonly { day: Weekday; short: string; plural: string }[] = [
  { day: "monday", short: "M", plural: "Mondays" },
  { day: "tuesday", short: "T", plural: "Tuesdays" },
  { day: "wednesday", short: "W", plural: "Wednesdays" },
  { day: "thursday", short: "T", plural: "Thursdays" },
  { day: "friday", short: "F", plural: "Fridays" },
  { day: "saturday", short: "S", plural: "Saturdays" },
  { day: "sunday", short: "S", plural: "Sundays" },
];

const WEEKDAY_SET: readonly Weekday[] = ["monday", "tuesday", "wednesday", "thursday", "friday"];

function joinWords(words: readonly string[]): string {
  if (words.length <= 1) return words.join("");
  return `${words.slice(0, -1).join(", ")} and ${words[words.length - 1] ?? ""}`;
}

function interval(minutes: number): string {
  if (minutes % 60 === 0) {
    const hours = minutes / 60;
    return hours === 1 ? "Every hour" : `Every ${String(hours)} hours`;
  }
  return `Every ${String(minutes)} minutes`;
}

/** "Every weekday at 09:00", "Mondays and Thursdays at 17:30", "Every 2 hours". */
export function describeSchedule(schedule: Schedule): string {
  switch (schedule.kind) {
    case "once":
      return `Once, ${schedule.date} at ${schedule.time}`;
    case "interval":
      return interval(schedule.minutes);
    case "weekly": {
      const chosen = WEEKDAYS.filter(({ day }) => schedule.days.includes(day));
      if (chosen.length === 7) return `Every day at ${schedule.time}`;
      if (
        chosen.length === WEEKDAY_SET.length &&
        chosen.every(({ day }) => WEEKDAY_SET.includes(day))
      ) {
        return `Every weekday at ${schedule.time}`;
      }
      return `${joinWords(chosen.map(({ plural }) => plural))} at ${schedule.time}`;
    }
  }
}

/** The time zone this computer is set to, for new automations. */
export function localTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** Every time zone the browser knows, for suggestions. */
export function knownTimeZones(): string[] {
  return Intl.supportedValuesOf("timeZone");
}

/** Formats an IANA time zone (like `America/Los_Angeles`) into a short label (`PST`, `PDT`, `UTC`). */
export function formatTimeZone(timeZone: string, at: Date = new Date()): string {
  try {
    const label = new Intl.DateTimeFormat("en-US", {
      timeZone,
      timeZoneName: "short",
    })
      .formatToParts(at)
      .find((part) => part.type === "timeZoneName")?.value;
    if (label !== undefined && label !== "") return label;
  } catch {
    // Unrecognized IANA zone: fall through to a cleaned leaf name.
  }
  const leaf = timeZone.split("/").pop() ?? timeZone;
  return leaf.replaceAll("_", " ");
}

/** Today's date as YYYY-MM-DD in local time. */
export function todayLocal(now: Date = new Date()): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}
