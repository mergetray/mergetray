/** Axis ticks and dates for the Metrics time series charts. */

import type { MetricsGrain } from "../bindings/MetricsGrain";

const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
] as const;

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"] as const;

/** Steps a scale may use, times a power of ten. */
const STEPS = [1, 2, 2.5, 5, 10] as const;

/** Drops floating-point noise: 0.30000000000000004 → 0.3. */
function clean(value: number): number {
  return Number(value.toPrecision(12));
}

/**
 * Gridline values from 0 to at least `max`, on round steps (1, 2, 2.5 or 5
 * times a power of ten), at most about `count` steps. `integer` keeps steps
 * whole for counts.
 */
export function niceTicks(
  max: number,
  { count = 4, integer = false }: { count?: number; integer?: boolean } = {},
): number[] {
  // Nothing to show: one step, so the baseline still has a scale.
  if (!(max > 0) || !Number.isFinite(max)) return [0, 1];
  const top = max;
  const raw = top / count;
  const magnitude = 10 ** Math.floor(Math.log10(raw));
  let step = magnitude * 10;
  for (const multiple of STEPS) {
    const candidate = clean(multiple * magnitude);
    if (integer && !Number.isInteger(candidate)) continue;
    if (candidate * count >= top) {
      step = candidate;
      break;
    }
  }
  if (integer) step = Math.max(1, step);
  const steps = Math.ceil(clean(top / step));
  return Array.from({ length: steps + 1 }, (_, index) => clean(index * step));
}

/**
 * The local calendar day a bucket starts on. The core lays buckets out with
 * one fixed UTC offset, so across a DST change a bucket can start at 23:00
 * the day before or 01:00: snap to the nearest local midnight.
 */
export function bucketDay(start: number): Date {
  const date = new Date(start);
  const day = date.getDate() + (date.getHours() >= 12 ? 1 : 0);
  return new Date(date.getFullYear(), date.getMonth(), day);
}

/** A labeled bucket on the time axis. */
export interface TimeTick {
  /** The bucket's position in the series. */
  index: number;
  /** The day of the month, or the month over a long period. */
  label: string;
  /** "Mmm YYYY" (or the year, over a long period) on a second line, where it changes. */
  context?: string;
}

/** Periods longer than this label month starts instead of days. */
const MONTHLY_AFTER_DAYS = 120;

/** Days in a day or week bucket. */
function grainDays(grain: MetricsGrain): number {
  return grain === "week" ? 7 : 1;
}

/**
 * Which buckets get a tick, at most about `maxTicks` of them. Each shows the
 * day of the month, with "Mmm YYYY" under the first and wherever the month
 * changes (`dropRepeatedYears` then trims the repeated years). Over long
 * periods, and by month, the ticks fall on month starts with the year under
 * the first and under January. By quarter they read "Q1", "Q2", … with the
 * year the same way.
 */
export function timeTicks(
  starts: readonly number[],
  grain: MetricsGrain,
  maxTicks: number,
): TimeTick[] {
  const dates = starts.map(bucketDay);
  const limit = Math.max(1, Math.floor(maxTicks));
  if (grain === "quarter") return quarterTicks(dates, limit);
  if (grain === "month") return monthTicks(dates, limit, true);
  if (dates.length * grainDays(grain) > MONTHLY_AFTER_DAYS) return monthTicks(dates, limit, false);

  const step = Math.ceil(dates.length / limit);
  const ticks: TimeTick[] = [];
  let previous: Date | null = null;
  dates.forEach((date, index) => {
    if (index % step !== 0) return;
    const tick: TimeTick = { index, label: String(date.getDate()) };
    if (previous?.getMonth() !== date.getMonth() || previous.getFullYear() !== date.getFullYear()) {
      tick.context = `${monthName(date)} ${String(date.getFullYear())}`;
    }
    ticks.push(tick);
    previous = date;
  });
  return ticks;
}

/**
 * Drops a tick's second line when the next tick's would overlap it. The later
 * one names the month or year that's starting, so it stays. Widths come from
 * the labels' lengths at `charWidth` pixels a character. In the worst case the
 * first label is start-aligned, so it reaches its full width right of its
 * tick, and the next is centered, so it reaches half its width left.
 */
export function spaceContexts(
  ticks: readonly TimeTick[],
  columnWidth: number,
  charWidth: number,
): TimeTick[] {
  return ticks.map((tick, position) => {
    const next = ticks[position + 1];
    if (tick.context === undefined || next?.context === undefined) return tick;
    const needed = (tick.context.length + next.context.length / 2) * charWidth;
    if ((next.index - tick.index) * columnWidth >= needed) return tick;
    return { index: tick.index, label: tick.label };
  });
}

/**
 * Keeps the year only on the first second line and wherever it rolls over:
 * "Jan 2026", "Feb", "Mar", …, "Jan 2027". Run it after `spaceContexts`, so
 * that if the first tick's line was dropped for room, the first one left still
 * names the year.
 */
export function dropRepeatedYears(ticks: readonly TimeTick[]): TimeTick[] {
  let shown: string | null = null;
  return ticks.map((tick) => {
    const year = tick.context?.match(/(\d{4})$/)?.[1];
    if (tick.context === undefined || year === undefined) return tick;
    if (year !== shown) {
      shown = year;
      return tick;
    }
    const month = tick.context.slice(0, -year.length).trimEnd();
    return month === "" ? { index: tick.index, label: tick.label } : { ...tick, context: month };
  });
}

/**
 * Month ticks. With `everyBucket` (a series by month) each bucket is a month;
 * otherwise the ticks go where a month starts among day or week buckets.
 */
function monthTicks(dates: Date[], limit: number, everyBucket: boolean): TimeTick[] {
  let indices: number[];
  if (everyBucket) {
    indices = dates.map((_, index) => index);
  } else {
    const changes: number[] = [];
    dates.forEach((date, index) => {
      const before = dates[index - 1];
      if (before !== undefined && before.getMonth() !== date.getMonth()) changes.push(index);
    });
    // The first bucket gets its own tick unless a month starts right after it.
    const first = changes[0];
    indices = first !== undefined && first <= 2 ? changes : [0, ...changes];
  }
  return yearTicks(dates, indices, limit, monthName);
}

/** Quarter ticks: one bucket a quarter, "Q1" to "Q4". */
function quarterTicks(dates: Date[], limit: number): TimeTick[] {
  return yearTicks(
    dates,
    dates.map((_, index) => index),
    limit,
    (date) => `Q${String(quarterOf(date))}`,
  );
}

/** Ticks at `indices`, thinned to `limit`, with the year under the first and
 *  wherever it changes. */
function yearTicks(
  dates: Date[],
  indices: number[],
  limit: number,
  label: (date: Date) => string,
): TimeTick[] {
  const step = Math.ceil(indices.length / limit);
  const ticks: TimeTick[] = [];
  let previousYear: number | null = null;
  indices.forEach((index, position) => {
    const date = dates[index];
    if (position % step !== 0 || date === undefined) return;
    const tick: TimeTick = { index, label: label(date) };
    if (previousYear !== date.getFullYear()) tick.context = String(date.getFullYear());
    ticks.push(tick);
    previousYear = date.getFullYear();
  });
  return ticks;
}

function quarterOf(date: Date): number {
  return Math.floor(date.getMonth() / 3) + 1;
}

function monthName(date: Date): string {
  return MONTHS[date.getMonth()] ?? "";
}

function weekdayName(date: Date): string {
  return WEEKDAYS[date.getDay()] ?? "";
}

/**
 * A bucket's date for a tooltip: "Fri, Jul 10, 2026" for a day, "Jul 6 – 12,
 * 2026" for a week, "Jul 2026" for a month, "Q3 2026 (Jul – Sep)" for a
 * quarter.
 */
export function tooltipDate(start: number, grain: MetricsGrain): string {
  const first = bucketDay(start);
  const year = String(first.getFullYear());
  if (grain === "month") return `${monthName(first)} ${year}`;
  if (grain === "quarter") {
    const lastMonth = new Date(first.getFullYear(), first.getMonth() + 2, 1);
    return `Q${String(quarterOf(first))} ${year} (${monthName(first)} – ${monthName(lastMonth)})`;
  }
  const monthDay = (date: Date) => `${monthName(date)} ${String(date.getDate())}`;
  if (grain === "day") return `${weekdayName(first)}, ${monthDay(first)}, ${year}`;
  const last = new Date(first);
  last.setDate(first.getDate() + grainDays(grain) - 1);
  if (first.getFullYear() !== last.getFullYear())
    return `${monthDay(first)}, ${String(first.getFullYear())} – ${monthDay(last)}, ${String(last.getFullYear())}`;
  const end = first.getMonth() === last.getMonth() ? String(last.getDate()) : monthDay(last);
  return `${monthDay(first)} – ${end}, ${String(last.getFullYear())}`;
}
