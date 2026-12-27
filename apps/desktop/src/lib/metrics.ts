/** Formatting for the Metrics view. */

import type { MetricsGrain } from "../bindings/MetricsGrain";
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

/** How a summary figure moved against the previous period. */
export interface Change {
  /** Which way the number went. */
  direction: "up" | "down" | "flat";
  /** How far, unsigned: "2", "12%". Empty when flat. */
  amount: string;
  /** Whether that's good news, bad news, or neither (null). */
  good: boolean | null;
  /** The whole comparison in words, for screen readers. */
  text: string;
}

/** How a count compares with the previous period, or null when there's
 *  nothing to say. More is better. */
export function countChange(now: number, before: number): Change | null {
  if (now === before) {
    if (before === 0) return null;
    return { direction: "flat", amount: "", good: null, text: "same as previous period" };
  }
  const difference = now - before;
  const amount = formatCount(Math.abs(difference));
  return {
    direction: difference > 0 ? "up" : "down",
    amount,
    good: difference > 0,
    text: `${difference > 0 ? "+" : "−"}${amount} vs. previous period`,
  };
}

/** How a duration compares with the previous period. Shorter is better, so a
 *  longer one points up but is bad news. */
export function durationChange(now: number | null, before: number | null): Change | null {
  if (now === null || before === null || before === 0) return null;
  const ratio = now / before;
  if (Math.abs(ratio - 1) < 0.05)
    return {
      direction: "flat",
      amount: "",
      good: null,
      text: "about the same as previous period",
    };
  const amount = `${String(Math.round(Math.abs(ratio - 1) * 100))}%`;
  return ratio < 1
    ? { direction: "down", amount, good: true, text: `${amount} faster vs. previous period` }
    : { direction: "up", amount, good: false, text: `${amount} slower vs. previous period` };
}

/** An insight split for emphasis: the point (before a colon, or the first
 *  sentence) and the detail after it, which may be empty. */
export function insightParts(text: string): { lead: string; rest: string } {
  const colon = text.indexOf(": ");
  const sentence = /\.\s+(?=\S)/.exec(text);
  const sentenceEnd = sentence ? sentence.index : -1;
  if (colon !== -1 && (sentenceEnd === -1 || colon < sentenceEnd))
    return { lead: text.slice(0, colon), rest: text.slice(colon + 2).trim() };
  if (sentence)
    return {
      lead: text.slice(0, sentence.index + 1),
      rest: text.slice(sentence.index + sentence[0].length),
    };
  return { lead: text, rest: "" };
}

/** Minutes east of UTC, as the core expects. */
export function utcOffsetMinutes(): number {
  return -new Date().getTimezoneOffset();
}

/** The grains worth offering for a period: ones that give it more than a bar
 *  or two. Weeks need more than 7 days, months a quarter, quarters a year. */
export function grainsFor(days: number): MetricsGrain[] {
  const grains: MetricsGrain[] = ["day"];
  if (days > 7) grains.push("week");
  if (days >= 90) grains.push("month");
  if (days >= 365) grains.push("quarter");
  return grains;
}

/** The grain for a period: the person's pick when the period offers it, or
 *  else by day up to 31 days and by week beyond, as the core decides. */
export function grainFor(days: number, chosen: MetricsGrain | null): MetricsGrain {
  if (chosen !== null && grainsFor(days).includes(chosen)) return chosen;
  return days <= 31 ? "day" : "week";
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
  /** 1–5 for a model, 6–8 for a provider, 0 for "Other" (which is gray). */
  slot: number;
}

/** How many Plasma stops each theme defines: `--plasma-1` … `--plasma-5`. */
const PLASMA_STOPS = 5;

/**
 * Colors for `count` series, spread evenly over the theme's part of the
 * Plasma scale (styles.css), so even two series sit far apart.
 */
export function scaleColors(count: number): string[] {
  if (count <= 0) return [];
  if (count === 1) return ["var(--plasma-1)"];
  return Array.from({ length: count }, (_, index) => {
    const stop = 1 + Math.round((index * (PLASMA_STOPS - 1)) / (count - 1));
    return `var(--plasma-${String(Math.min(PLASMA_STOPS, stop))})`;
  });
}

/** Each series' color, in order: Plasma for named ones, gray for "Other". */
export function seriesColors(series: readonly { slot: number }[]): string[] {
  const scale = scaleColors(series.filter((entry) => entry.slot !== 0).length);
  let named = 0;
  return series.map((entry) => {
    if (entry.slot === 0) return "var(--series-other)";
    const color = scale[named] ?? "var(--series-other)";
    named += 1;
    return color;
  });
}

/** A check that reads on every Plasma fill in the current theme. */
export const SERIES_CHECK = "var(--series-check)";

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

/**
 * The models a chart draws: the period's, in its order, then any that appear
 * only in the series. The first bucket can start before the period does, so a
 * model used only in those leading days would otherwise have no series.
 */
export function chartModels<Model extends { provider: string; model: string }>(
  models: readonly Model[],
  buckets: readonly { models: readonly Model[] }[],
): Model[] {
  const seen = new Set(models.map(modelKey));
  const extra: Model[] = [];
  for (const bucket of buckets)
    for (const model of bucket.models) {
      const key = modelKey(model);
      if (seen.has(key)) continue;
      seen.add(key);
      extra.push(model);
    }
  return [...models, ...extra];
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
