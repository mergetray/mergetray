/**
 * Sample metrics for the browser preview. The numbers are made up (but steady
 * for a given period); the core computes the real ones from recorded facts.
 */

import type { HandsOffScore } from "../bindings/HandsOffScore";
import type { Metrics } from "../bindings/Metrics";
import type { MetricsBucket } from "../bindings/MetricsBucket";
import type { MetricsQuery } from "../bindings/MetricsQuery";
import type { ModelUsage } from "../bindings/ModelUsage";
import type { PeriodTotals } from "../bindings/PeriodTotals";
import type { Repository } from "../bindings/Repository";
import type { Suggestion } from "../bindings/Suggestion";
import type { Tokens } from "../bindings/Tokens";
import { DAY, HOUR, MINUTE } from "../lib/format";
import { CUTS } from "../lib/metrics";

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

function bucketTotals(seed: number, days: number): PeriodTotals {
  const activity = days * (0.4 + noise(seed));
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

const dismissed = new Set<string>();

/** Hides a sample suggestion until the preview reloads. */
export function dismissMockSuggestion(id: string): void {
  dismissed.add(id);
}

function mockSuggestions(
  repository: Repository | undefined,
  semiAutomatic: string,
): Suggestion[] {
  const step: Suggestion[] =
    repository === undefined
      ? []
      : [
          {
            kind: "step",
            id: `step:${repository.id}:review`,
            label: "Agent review",
            repository:
              repository.repo === null
                ? repository.clonePath
                : `${repository.repo.owner}/${repository.repo.name}`,
            byHand: 11,
            streams: 12,
            accept: {
              type: "set_repository_workflow",
              repositoryId: repository.id,
              workflowId: semiAutomatic,
              kind: "own_streams",
            },
            effects: [
              "New streams in this repository use Semi-automatic instead of Manual.",
              "These start on their own: Build, Agent review, Address findings, Review the fixes, Address new findings.",
              "A stream is marked done when its pull request merges.",
              "Claude Code and Pi can’t run your repository’s checks in steps that start on their own.",
            ],
          },
        ];
  const command: Suggestion = {
    kind: "command",
    id: "command:pnpm test",
    command: "pnpm test",
    approvals: 40,
    sessions: 9,
  };
  return [...step, command].filter((suggestion) => !dismissed.has(suggestion.id));
}

/** Today has too little to score. */
function mockHandsOff(days: number): HandsOffScore {
  const automatic = Math.round(days * 1.6);
  const byHand = Math.round(days * 0.7);
  const steps = automatic + byHand;
  const minimum = 5;
  const score = steps < minimum ? null : Math.floor((automatic * 100) / steps);
  const level = score === null || score < 80 ? null : Math.floor(((score - 80) * 11) / 20) + 1;
  return {
    automatic,
    byHand,
    score,
    cut: score === null ? null : (CUTS[Math.min(4, Math.floor(score / 20))]?.cut ?? null),
    level,
    a5: level !== null && level >= 8,
    minimum,
  };
}

export function mockMetrics(
  query: MetricsQuery,
  repository: Repository | undefined,
  semiAutomatic: string,
): Metrics {
  const bucketHours = query.days === 1 ? 1 : query.days <= 31 ? 24 : 168;
  const bucketDays = bucketHours / 24;
  const count = Math.ceil(query.days / bucketDays);
  const midnight = new Date();
  midnight.setHours(24, 0, 0, 0);
  const end = midnight.getTime();
  const start = end - count * bucketHours * HOUR;
  const day = Math.floor(start / DAY);
  const now = Date.now();
  // An hour's sample is a tenth of a day's, or rounding would leave nothing.
  const scale = Math.max(bucketDays, 0.1);
  const series: MetricsBucket[] = Array.from({ length: count }, (_, index) => {
    const seed = day + index * bucketDays;
    const bucketStart = start + index * bucketHours * HOUR;
    const elapsedTime = Math.max(0, Math.min(bucketHours * HOUR, now - bucketStart));
    const totals = bucketTotals(seed, elapsedTime === 0 ? 0 : scale);
    return {
      start: bucketStart,
      agentRunningTime: elapsedTime * (0.15 + noise(seed) * 0.55),
      elapsedTime,
      totals,
      models: modelsFor(totals, seed),
    };
  });
  const current = {
    ...sum(series.map((bucket) => bucket.totals)),
    medianTimeToFinish: 2.6 * DAY,
  };
  const previous = {
    ...sum(
      Array.from({ length: count }, (_, i) => bucketTotals(day - (i + 1) * bucketDays, scale)),
    ),
    medianTimeToFinish: 3.4 * DAY,
  };
  return {
    start,
    end,
    bucketHours,
    agentRunningTime: series.reduce((total, bucket) => total + bucket.agentRunningTime, 0),
    elapsedTime: series.reduce((total, bucket) => total + bucket.elapsedTime, 0),
    current,
    previous,
    series,
    models: MODELS.map(([provider, model, name]) => {
      const across = series.flatMap((bucket) =>
        bucket.models.filter((m) => m.provider === provider && m.model === model),
      );
      const add = (pick: (m: ModelUsage) => number) => across.reduce((n, m) => n + pick(m), 0);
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
    handsOff: mockHandsOff(query.days),
    suggestions: mockSuggestions(repository, semiAutomatic),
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
