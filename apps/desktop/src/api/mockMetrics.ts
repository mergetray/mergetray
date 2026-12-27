/**
 * Sample metrics for the browser preview. The numbers are made up (but steady
 * for a given period); the core computes the real ones from recorded facts.
 */

import type { Metrics } from "../bindings/Metrics";
import type { MetricsBucket } from "../bindings/MetricsBucket";
import type { MetricsGrain } from "../bindings/MetricsGrain";
import type { MetricsQuery } from "../bindings/MetricsQuery";
import type { ModelUsage } from "../bindings/ModelUsage";
import type { PeriodTotals } from "../bindings/PeriodTotals";
import type { Tokens } from "../bindings/Tokens";
import { DAY, HOUR, MINUTE } from "../lib/format";

/** A repeatable 0–1 value for a bucket and measure. */
function noise(seed: number): number {
  const x = Math.sin(seed * 12.9898) * 43758.5453;
  return x - Math.floor(x);
}

function tokens(scale: number): Tokens {
  const input = Math.round(scale * 1_400_000);
  return {
    input,
    cachedInput: Math.round(input * 0.72),
    output: Math.round(scale * 38_000),
    reasoning: Math.round(scale * 9_000),
  };
}

function sum(buckets: PeriodTotals[]): PeriodTotals {
  const add = (pick: (t: PeriodTotals) => number) => buckets.reduce((n, t) => n + pick(t), 0);
  return {
    streamsStarted: add((t) => t.streamsStarted),
    streamsFinished: add((t) => t.streamsFinished),
    syncedFinished: add((t) => t.syncedFinished),
    pullRequestsMerged: add((t) => t.pullRequestsMerged),
    sessionsStarted: add((t) => t.sessionsStarted),
    turnsFinished: add((t) => t.turnsFinished),
    tokens: {
      input: add((t) => t.tokens.input),
      cachedInput: add((t) => t.tokens.cachedInput),
      output: add((t) => t.tokens.output),
      reasoning: add((t) => t.tokens.reasoning),
    },
    medianTimeToFinish: null,
  };
}

/** Totals scaled to the share of a bucket inside the period. */
function scaleTotals(totals: PeriodTotals, share: number): PeriodTotals {
  const scale = (n: number) => Math.round(n * share);
  return {
    streamsStarted: scale(totals.streamsStarted),
    streamsFinished: scale(totals.streamsFinished),
    syncedFinished: scale(totals.syncedFinished),
    pullRequestsMerged: scale(totals.pullRequestsMerged),
    sessionsStarted: scale(totals.sessionsStarted),
    turnsFinished: scale(totals.turnsFinished),
    tokens: {
      input: scale(totals.tokens.input),
      cachedInput: scale(totals.tokens.cachedInput),
      output: scale(totals.tokens.output),
      reasoning: scale(totals.tokens.reasoning),
    },
    medianTimeToFinish: null,
  };
}

function bucketTotals(seed: number, days: number): PeriodTotals {
  const activity = days * (1.5 + 3 * noise(seed));
  return {
    streamsStarted: Math.round(activity * 0.9),
    streamsFinished: Math.round(activity * 0.7 * noise(seed + 1)),
    syncedFinished: Math.round(activity * 0.2 * noise(seed + 2)),
    pullRequestsMerged: Math.round(activity * 0.8 * noise(seed + 3)),
    sessionsStarted: Math.round(activity * 1.6),
    turnsFinished: Math.round(activity * 9 * noise(seed + 4)),
    tokens: tokens(activity * noise(seed + 5)),
    medianTimeToFinish: null,
  };
}

const MODELS: [ModelUsage["provider"], string, string, number][] = [
  ["claude_code", "claude-opus-5-5", "Opus 5.5", 0.55],
  ["codex", "gpt-5.3-codex", "gpt-5.3-codex", 0.3],
  ["claude_code", "claude-haiku-4-5", "Haiku 4.5", 0.15],
];

/** Splits a stretch's totals across the sample models, shifting a little by seed.
 *  Counts stay fractional here so the period's totals add up after rounding. */
function modelsFor(totals: PeriodTotals, seed: number): ModelUsage[] {
  const weights = MODELS.map(([, , , share], index) => share * (0.6 + noise(seed + index * 7)));
  const sum = weights.reduce((n, w) => n + w, 0);
  return MODELS.map(([provider, model, name], index) => {
    const share = (weights[index] ?? 0) / sum;
    return {
      provider,
      model,
      name,
      sessionsStarted: totals.sessionsStarted * share,
      turnsFinished: totals.turnsFinished * share,
      tokens: {
        input: Math.round(totals.tokens.input * share),
        cachedInput: Math.round(totals.tokens.cachedInput * share),
        output: Math.round(totals.tokens.output * share),
        reasoning: Math.round(totals.tokens.reasoning * share),
      },
    };
  });
}

/**
 * Each bucket's start, then the period's end, as the core lays them out: days
 * and weeks count whole buckets back from the end; months and quarters start
 * on the first of the month (or quarter) the period's first day falls in.
 */
function bucketBounds(days: number, grain: MetricsGrain, end: number): number[] {
  if (grain === "day" || grain === "week") {
    const step = grain === "day" ? 1 : 7;
    const count = Math.ceil(days / step);
    return Array.from({ length: count + 1 }, (_, index) => end - (count - index) * step * DAY);
  }
  const months = grain === "month" ? 1 : 3;
  const first = new Date(end - days * DAY);
  const year = first.getFullYear();
  const month = Math.floor(first.getMonth() / months) * months;
  const bounds: number[] = [];
  for (let index = 0; ; index += 1) {
    const start = new Date(year, month + index * months, 1).getTime();
    if (start >= end) break;
    bounds.push(start);
  }
  return [...bounds, end];
}

export function mockMetrics(query: MetricsQuery): Metrics {
  // As the core does: the asked-for grain, or by day up to 31 days.
  const grain = query.grain ?? (query.days <= 31 ? "day" : "week");
  const midnight = new Date();
  midnight.setHours(24, 0, 0, 0);
  const end = midnight.getTime();
  // As in the core, totals cover exactly the period; the series can reach
  // back further, to a whole first bucket.
  const start = end - query.days * DAY;
  const bounds = bucketBounds(query.days, grain, end);
  const seriesStart = bounds[0] ?? start;
  const lengths = bounds.slice(1).map((next, index) => next - (bounds[index] ?? next));
  const series: MetricsBucket[] = lengths.map((length, index) => {
    const bucketStart = bounds[index] ?? seriesStart;
    const seed = Math.floor(bucketStart / DAY);
    const totals = bucketTotals(seed, length / DAY);
    const elapsedTime = Math.max(0, Math.min(length, Date.now() - bucketStart));
    return {
      start: bucketStart,
      agentRunningTime: elapsedTime * (0.15 + noise(seed) * 0.55),
      elapsedTime,
      totals,
      models: modelsFor(totals, seed),
    };
  });
  // Each bucket's share inside the period: less than whole only for a first
  // bucket that starts before it.
  const shares = series.map((bucket, index) => {
    const length = lengths[index] ?? 0;
    return length === 0 ? 0 : Math.min(1, (bucket.start + length - start) / length);
  });
  const inPeriod = series.map((bucket, index) => ({
    bucket,
    share: shares[index] ?? 0,
    totals: scaleTotals(bucket.totals, shares[index] ?? 0),
  }));
  const current = {
    ...sum(inPeriod.map((entry) => entry.totals)),
    medianTimeToFinish: 2.6 * DAY,
  };
  const previous = {
    // The same number of days just before.
    ...bucketTotals(Math.floor(start / DAY) - query.days, query.days),
    medianTimeToFinish: 3.4 * DAY,
  };
  return {
    start,
    end,
    grain,
    agentRunningTime: inPeriod.reduce(
      (total, { bucket, share }) => total + bucket.agentRunningTime * share,
      0,
    ),
    elapsedTime: inPeriod.reduce(
      (total, { bucket, share }) => total + bucket.elapsedTime * share,
      0,
    ),
    current,
    previous,
    series,
    models: MODELS.map(([provider, model, name]) => {
      const across = inPeriod.flatMap(({ bucket, share }) =>
        bucket.models
          .filter((m) => m.provider === provider && m.model === model)
          .map((m) => ({ m, share })),
      );
      const add = (pick: (m: ModelUsage) => number) =>
        across.reduce((n, { m, share }) => n + pick(m) * share, 0);
      return {
        provider,
        model,
        name,
        sessionsStarted: Math.round(add((m) => m.sessionsStarted)),
        turnsFinished: Math.round(add((m) => m.turnsFinished)),
        tokens: {
          input: add((m) => m.tokens.input),
          cachedInput: add((m) => m.tokens.cachedInput),
          output: add((m) => m.tokens.output),
          reasoning: add((m) => m.tokens.reasoning),
        },
      };
    }).sort((a, b) => b.tokens.input + b.tokens.output - (a.tokens.input + a.tokens.output)),
    flow: {
      agentWorking: current.turnsFinished * 6 * MINUTE,
      medianTurn: 5.5 * MINUTE,
      medianResponse: 2.3 * HOUR,
      responses: current.turnsFinished,
      turnsCompleted: Math.round(current.turnsFinished * 0.84),
      turnsInterrupted: Math.round(current.turnsFinished * 0.12),
      turnsFailed: Math.round(current.turnsFinished * 0.04),
      approvals: 14,
      medianApproval: 18 * MINUTE,
      checksFailed: 9,
      pullRequestsWithFailedChecks: 5,
      changesRequested: 4,
      mergedWithoutFailures: Math.max(0, current.pullRequestsMerged - 5),
      medianTimeToMerge: 19 * HOUR,
    },
    tokensSince: start + 3 * DAY,
    wins: [
      {
        id: "finished_more",
        text: `You finished ${String(current.streamsFinished)} streams.`,
      },
      {
        id: "finishing_faster",
        text: "Streams are finishing faster: a median of 2.6 days, down from 3.4.",
      },
      { id: "cache", text: "72% of the input agents read came from cache." },
    ],
    opportunities: [
      {
        id: "slow_response",
        text: "Agents wait on you longer than they work: a median of 2 hours after each turn, against 6 minutes of work. Reviewing results sooner is the quickest speed-up.",
      },
      {
        id: "failed_checks",
        text: "Checks failed 9 times on 5 pull requests. Having agents run the checks before they push saves round trips.",
      },
    ],
  };
}
