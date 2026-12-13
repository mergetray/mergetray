/** Formatting for the Metrics view. */

import { DAY, HOUR, MINUTE } from "./format";

/** A duration, short: "45 min", "3.5 h", "2.1 days". */
export function formatDuration(millis: number): string {
  if (millis < MINUTE) return "<1 min";
  if (millis < HOUR) return `${String(Math.round(millis / MINUTE))} min`;
  if (millis < DAY) return `${trimmed(millis / HOUR)} h`;
  const days = millis / DAY;
  return `${trimmed(days)} ${days >= 0.95 && days < 1.05 ? "day" : "days"}`;
}

/** One decimal below ten, whole numbers above. */
function trimmed(value: number): string {
  return value < 10 ? String(Math.round(value * 10) / 10) : String(Math.round(value));
}

/** A count, compact: 950, 12.3K, 4.1M, 2.2B. */
export function formatCount(value: number): string {
  const units: [number, string][] = [
    [1e9, "B"],
    [1e6, "M"],
    [1e3, "K"],
  ];
  for (const [size, unit] of units) {
    if (Math.abs(value) >= size) return `${trimmed(value / size)}${unit}`;
  }
  return String(Math.round(value));
}

/** How a count compares with the period before, or null when there's nothing to say.
 *  `up` is null when it didn't change. */
export function countChange(
  now: number,
  before: number,
): { text: string; up: boolean | null } | null {
  if (now === before) return before === 0 ? null : { text: "same as before", up: null };
  const difference = now - before;
  return {
    text: `${difference > 0 ? "+" : "−"}${formatCount(Math.abs(difference))} vs. before`,
    up: difference > 0,
  };
}

/** How a duration compares with the period before. Shorter is better. */
export function durationChange(
  now: number | null,
  before: number | null,
): { text: string; faster: boolean } | null {
  if (now === null || before === null || before === 0) return null;
  const ratio = now / before;
  if (Math.abs(ratio - 1) < 0.05) return { text: "about the same", faster: true };
  const percent = Math.round(Math.abs(ratio - 1) * 100);
  return ratio < 1
    ? { text: `${String(percent)}% faster`, faster: true }
    : { text: `${String(percent)}% slower`, faster: false };
}

/** A bucket's label: "Mar 4" for a day, "Mar 4 – 10" for a week. */
export function bucketLabel(start: number, bucketDays: number): string {
  const first = new Date(start);
  const day = (date: Date) =>
    date.toLocaleDateString(undefined, { month: "short", day: "numeric" });
  if (bucketDays <= 1) return day(first);
  const last = new Date(start + (bucketDays - 1) * DAY);
  return first.getMonth() === last.getMonth()
    ? `${day(first)} – ${String(last.getDate())}`
    : `${day(first)} – ${day(last)}`;
}

/** Minutes east of UTC, as the core expects. */
export function utcOffsetMinutes(): number {
  return -new Date().getTimezoneOffset();
}

/** A share, as a whole percentage. */
export function percent(part: number, whole: number): string {
  return whole === 0 ? "0%" : `${String(Math.round((part / whole) * 100))}%`;
}

/** The models a chart shows, each with a color slot; the rest fold into "Other". */
export interface ModelSeries {
  /** `provider:model`, or "other". */
  key: string;
  name: string;
  /** 1–5 for a model, 0 for "Other". */
  slot: number;
}

/** Models shown on their own before the rest fold into "Other". */
const MODELS_SHOWN = 5;

export function modelKey(model: { provider: string; model: string }): string {
  return `${model.provider}:${model.model}`;
}

/**
 * The period's models, most tokens first (as the core sends them), each with
 * a fixed color slot. Past `MODELS_SHOWN`, the rest are one "Other" series.
 */
export function modelSeries(
  models: readonly { provider: string; model: string; name: string }[],
  byProvider = false,
): ModelSeries[] {
  if (byProvider) {
    const names = new Set(models.map(providerName));
    return ["OpenAI", "Anthropic", "Google", "Other"].flatMap((name, index) =>
      names.has(name) ? [{ key: `provider:${name}`, name, slot: index === 3 ? 0 : index + 6 }] : [],
    );
  }
  const shown = models.slice(0, MODELS_SHOWN).map((model, index) => ({
    key: modelKey(model),
    name: model.name,
    slot: index + 1,
  }));
  return models.length > MODELS_SHOWN
    ? [...shown, { key: "other", name: "Other", slot: 0 }]
    : shown;
}

/** Which series a model belongs to. */
export function seriesKeyOf(
  series: readonly ModelSeries[],
  model: { provider: string; model: string },
): string {
  const providerKey = `provider:${providerName(model)}`;
  if (series.some((entry) => entry.key === providerKey)) return providerKey;
  const key = modelKey(model);
  return series.some((entry) => entry.key === key) ? key : "other";
}

/** Pi and Antigravity report the model id independently of their harness. */
function providerName(model: { provider: string; model: string }): string {
  if (model.provider === "codex") return "OpenAI";
  if (model.provider === "claude_code") return "Anthropic";
  const id = model.model.toLowerCase();
  if (/^(openai[/:]|gpt-|o[134]-)/.test(id)) return "OpenAI";
  if (/^(anthropic[/:]|claude-)/.test(id)) return "Anthropic";
  if (/^(google[/:]|gemini-)/.test(id)) return "Google";
  return "Other";
}
