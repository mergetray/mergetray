import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useState, type ReactNode } from "react";

import { apiErrorOf } from "../api";
import { useMetrics } from "../api/queries";
import type { Insight } from "../bindings/Insight";
import type { Metrics } from "../bindings/Metrics";
import type { MetricsBucket } from "../bindings/MetricsBucket";
import type { ModelUsage } from "../bindings/ModelUsage";
import {
  bucketLabel,
  bucketWord,
  countChange,
  durationChange,
  formatCount,
  formatDuration,
  modelKey,
  modelSeries,
  percent,
  seriesKeyOf,
  type ModelSeries,
} from "../lib/metrics";
import { readStored, writeStored } from "../lib/storage";
import { ErrorNotice } from "./ErrorNotice";
import { Score, Suggestions } from "./HandsOff";
import { SegmentedControl } from "./SegmentedControl";
import { useScrolledHead } from "./useScrolledHead";

const RANGES = [
  { days: 1, label: "Today" },
  { days: 7, label: "7 days" },
  { days: 30, label: "30 days" },
  { days: 90, label: "90 days" },
  { days: 365, label: "Year" },
] as const;

const RANGE_KEY = "mergetray.metricsDays";

function loadDays(): number {
  const stored = Number(readStored(RANGE_KEY));
  return RANGES.some((range) => range.days === stored) ? stored : 30;
}

/** What could run by itself, how work moved over a period, and what the agents used. */
export function MetricsView({
  chrome = null,
  onOpenApprovals,
}: {
  chrome?: ReactNode;
  onOpenApprovals: () => void;
}) {
  const [days, setDays] = useState(loadDays);
  const metrics = useMetrics(days);
  const head = useScrolledHead();

  return (
    <div className="main-content metrics-view">
      <div ref={head} className="sticky-head metrics-sticky-head">
        <header className="metrics-header" data-tauri-drag-region>
          <div className="page-title-with-chrome">
            {chrome}
            <h1 className="stream-title">Metrics</h1>
          </div>
          <SegmentedControl
            label="Period"
            value={days}
            options={RANGES.map((range) => ({ value: range.days, label: range.label }))}
            onChange={(next) => {
              setDays(next);
              writeStored(RANGE_KEY, String(next));
            }}
          />
        </header>
      </div>
      {metrics.error !== null && <ErrorNotice error={apiErrorOf(metrics.error)} />}
      {metrics.data && (
        <>
          <Suggestions suggestions={metrics.data.suggestions} onOpenApprovals={onOpenApprovals} />
          <Score handsOff={metrics.data.handsOff} />
          <Headline metrics={metrics.data} />
          <div className="metrics-columns">
            <InsightList
              title="Going well"
              empty="Finish a stream or two and the wins show up here."
              insights={metrics.data.wins}
              tone="good"
            />
            <InsightList
              title="Room to improve"
              empty="Nothing stands out. Work is flowing."
              insights={metrics.data.opportunities}
              tone="improve"
            />
          </div>
          <section className="metrics-card">
            <h2>Time with an agent running</h2>
            <p className="text-[var(--text-muted)]">
              {bucketWord(metrics.data.bucketHours)} At least one turn running, including waits.
              Today counts only elapsed time. Hover or focus a bar for its percentage.
            </p>
            <BarChart
              series={[AGENT_ACTIVITY]}
              buckets={metrics.data.series}
              bucketHours={metrics.data.bucketHours}
              maximum={100}
              height={192}
              summary={percent(metrics.data.agentRunningTime, metrics.data.elapsedTime)}
            />
          </section>
          <Output metrics={metrics.data} />
          <Models metrics={metrics.data} />
        </>
      )}
    </div>
  );
}

// ---- headline ---------------------------------------------------------------

function Headline({ metrics }: { metrics: Metrics }) {
  const { current, previous } = metrics;
  const time = durationChange(current.medianTimeToFinish, previous.medianTimeToFinish);
  return (
    <section className="metrics-tiles" aria-label="Summary">
      <Tile
        label="Streams finished"
        value={String(current.streamsFinished)}
        change={countChange(current.streamsFinished, previous.streamsFinished)}
        note={
          current.syncedFinished > 0
            ? `plus ${String(current.syncedFinished)} synced pull request${current.syncedFinished === 1 ? "" : "s"}`
            : `${String(current.streamsStarted)} started`
        }
      />
      <Tile
        label="Time to finish"
        value={
          current.medianTimeToFinish === null ? "—" : formatDuration(current.medianTimeToFinish)
        }
        change={time && { text: time.text, up: time.faster }}
        note="median, start to done"
      />
      <Tile
        label="Pull requests merged"
        value={String(current.pullRequestsMerged)}
        change={countChange(current.pullRequestsMerged, previous.pullRequestsMerged)}
      />
      <Tile
        label="Agent sessions"
        value={String(current.sessionsStarted)}
        change={countChange(current.sessionsStarted, previous.sessionsStarted)}
        note={`${String(current.turnsFinished)} turns`}
      />
      <Tile
        label="Time with an agent running"
        value={percent(metrics.agentRunningTime, metrics.elapsedTime)}
        note="elapsed period, including waits"
      />
      <Tile
        label="Agent time"
        value={formatDuration(metrics.flow.agentWorking)}
        note="working on turns"
      />
      <Tile
        label="Tokens"
        value={formatCount(current.tokens.input + current.tokens.output)}
        change={countChange(
          current.tokens.input + current.tokens.output,
          previous.tokens.input + previous.tokens.output,
        )}
        neutralChange
        note={`${percent(current.tokens.cachedInput, current.tokens.input)} of input from cache`}
      />
    </section>
  );
}

function Tile({
  label,
  value,
  change,
  note,
  neutralChange = false,
}: {
  label: string;
  value: string;
  change?: { text: string; up: boolean | null } | null;
  note?: string;
  /** More isn't better or worse (tokens), so the change isn't colored. */
  neutralChange?: boolean;
}) {
  let changeClass = "metrics-change";
  if (change?.up != null && !neutralChange)
    changeClass += change.up ? " metrics-change-good" : " metrics-change-bad";
  return (
    <div className="metrics-tile">
      <span className="metrics-tile-label">{label}</span>
      <strong className="metrics-tile-value">{value}</strong>
      {change && <span className={changeClass}>{change.text}</span>}
      {note !== undefined && <span className="metrics-tile-note">{note}</span>}
    </div>
  );
}

// ---- insights ---------------------------------------------------------------

function InsightList({
  title,
  empty,
  insights,
  tone,
}: {
  title: string;
  empty: string;
  insights: Insight[];
  tone: "good" | "improve";
}) {
  return (
    <section className={`metrics-card metrics-insights metrics-insights-${tone}`}>
      <h2>{title}</h2>
      {insights.length === 0 ? (
        <p className="text-[var(--text-muted)]">{empty}</p>
      ) : (
        <ul>
          {insights.map((insight) => (
            <li key={insight.id}>{insight.text}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

// ---- output -----------------------------------------------------------------

interface Series {
  title: string;
  value: (bucket: MetricsBucket) => number;
  format: (value: number) => string;
  color?: string;
}

const OUTPUT_SERIES: Series[] = [
  {
    title: "Streams finished",
    value: (b) => b.totals.streamsFinished,
    format: String,
    color: "var(--series-1)",
  },
  {
    title: "PRs merged",
    value: (b) => b.totals.pullRequestsMerged,
    format: String,
    color: "var(--series-2)",
  },
];

const AGENT_ACTIVITY: Series = {
  title: "Agent running",
  value: (bucket) =>
    bucket.elapsedTime === 0 ? 0 : (bucket.agentRunningTime / bucket.elapsedTime) * 100,
  format: (value) => percent(value, 100),
};

function Output({ metrics }: { metrics: Metrics }) {
  return (
    <section className="metrics-card">
      <h2>Output</h2>
      <p className="text-[var(--text-muted)]">
        {bucketWord(metrics.bucketHours)} Hover or focus a pair of bars for its numbers.
      </p>
      <BarChart
        series={OUTPUT_SERIES}
        buckets={metrics.series}
        bucketHours={metrics.bucketHours}
        height={192}
      />
    </section>
  );
}

function ChartPlot({
  ticks,
  height,
  axis,
  children,
}: {
  ticks: readonly [top: string, mid: string, bottom: string];
  height?: number;
  axis: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="metrics-plot">
      <div className="metrics-y-axis" aria-hidden="true" style={height ? { height } : undefined}>
        <span>{ticks[0]}</span>
        <span>{ticks[1]}</span>
        <span>{ticks[2]}</span>
      </div>
      <div className="metrics-plot-area">
        <div className="metrics-gridlines" aria-hidden="true">
          <span className="metrics-gridline" />
          <span className="metrics-gridline" />
          <span className="metrics-gridline" />
        </div>
        {children}
      </div>
      {axis}
    </div>
  );
}

function BarChart({
  series,
  buckets,
  bucketHours,
  maximum,
  height,
  summary,
}: {
  series: Series[];
  buckets: MetricsBucket[];
  bucketHours: number;
  maximum?: number;
  height: number;
  summary?: string;
}) {
  const [hovered, setHovered] = useState<number | null>(null);
  const rawMax = Math.max(
    1,
    ...buckets.flatMap((bucket) => series.map((entry) => entry.value(bucket))),
  );
  // Keep integer count charts on an even ceiling so the 50% gridline is a whole number.
  const max = maximum ?? (rawMax % 2 === 0 ? rawMax : rawMax + 1);
  const ticks: readonly [string, string, string] =
    maximum === 100 ? ["100%", "50%", "0%"] : [String(max), String(Math.round(max / 2)), "0"];
  const shown = hovered === null ? null : buckets[hovered];
  return (
    <figure className="metrics-chart">
      <figcaption>
        <ul className="metrics-legend metrics-chart-readout">
          {series.map((entry) => (
            <li key={entry.title}>
              {entry.color && (
                <span className="metrics-swatch" style={{ background: entry.color }} />
              )}
              {entry.title}
              <strong>
                {shown
                  ? entry.format(entry.value(shown))
                  : (summary ??
                    entry.format(buckets.reduce((sum, bucket) => sum + entry.value(bucket), 0)))}
              </strong>
              {!shown && summary !== undefined && <span>of elapsed time</span>}
            </li>
          ))}
          {!shown && summary === undefined && <li>in total</li>}
        </ul>
        {shown && (
          <span className="metrics-chart-readout">{bucketLabel(shown.start, bucketHours)}</span>
        )}
      </figcaption>
      <ChartPlot
        ticks={ticks}
        height={height}
        axis={<ChartAxis buckets={buckets} bucketHours={bucketHours} />}
      >
        <div
          className="metrics-bars"
          style={{ height }}
          role="group"
          aria-label={series.map((entry) => entry.title).join(" and ")}
          onMouseLeave={() => {
            setHovered(null);
          }}
        >
          {buckets.map((bucket, index) => (
            <div
              key={bucket.start}
              className={
                hovered === index ? "metrics-bar-slot metrics-bar-slot-hovered" : "metrics-bar-slot"
              }
              tabIndex={0}
              aria-label={`${bucketLabel(bucket.start, bucketHours)}: ${series.map((entry) => `${entry.title} ${entry.format(entry.value(bucket))}`).join(", ")}`}
              onFocus={() => {
                setHovered(index);
              }}
              onBlur={() => {
                setHovered(null);
              }}
              onMouseEnter={() => {
                setHovered(index);
              }}
            >
              {series.map((entry) => (
                <div
                  key={entry.title}
                  className="metrics-bar"
                  style={{
                    height: `${String((entry.value(bucket) / max) * 100)}%`,
                    background: entry.color,
                  }}
                />
              ))}
            </div>
          ))}
        </div>
      </ChartPlot>
    </figure>
  );
}

/** The first and last bucket labels under a chart. */
function ChartAxis({ buckets, bucketHours }: { buckets: MetricsBucket[]; bucketHours: number }) {
  const first = buckets[0];
  const last = buckets[buckets.length - 1];
  if (!first || !last) return null;
  return (
    <div className="metrics-axis">
      <span>{bucketLabel(first.start, Math.min(bucketHours, 24))}</span>
      <span>{bucketLabel(last.start, bucketHours)}</span>
    </div>
  );
}

// ---- models -------------------------------------------------------------------

function totalTokens(model: ModelUsage): number {
  return model.tokens.input + model.tokens.output;
}

/** A measure split by model. */
interface Split {
  label: string;
  format: (value: number) => string;
  value: (model: ModelUsage) => number;
}

const SPLITS: Split[] = [
  { label: "Tokens", format: formatCount, value: totalTokens },
  { label: "Sessions", format: String, value: (m) => m.sessionsStarted },
  { label: "Turns", format: String, value: (m) => m.turnsFinished },
];

/** Each series' total of a measure, in series order. */
function totalsBySeries(
  series: readonly ModelSeries[],
  models: readonly ModelUsage[],
  value: (model: ModelUsage) => number,
): number[] {
  const totals = new Map<string, number>();
  for (const model of models) {
    const key = seriesKeyOf(series, model);
    totals.set(key, (totals.get(key) ?? 0) + value(model));
  }
  return series.map((entry) => totals.get(entry.key) ?? 0);
}

function Models({ metrics }: { metrics: Metrics }) {
  const { models, tokensSince, start } = metrics;
  const [grouping, setGrouping] = useState("provider");
  const series = modelSeries(models, grouping === "provider");
  const tokenShares = totalsBySeries(series, models, totalTokens);
  const tokenTotal = tokenShares.reduce((sum, value) => sum + value, 0);
  return (
    <section className="metrics-card">
      <h2>Models</h2>
      <SegmentedControl
        label="Group model usage"
        value={grouping}
        onChange={setGrouping}
        options={[
          { value: "provider", label: "Provider" },
          { value: "model", label: "Model" },
        ]}
        size="compact"
      />
      {tokensSince === null ? (
        <p className="text-[var(--text-muted)]">
          No token counts yet. They&apos;re recorded for sessions from this version on.
        </p>
      ) : (
        tokensSince > start && (
          <p className="text-[var(--text-muted)]">
            Token counts start {new Date(tokensSince).toLocaleDateString()}; earlier sessions have
            none.
          </p>
        )
      )}
      {models.length === 0 ? (
        <p className="text-[var(--text-muted)]">No agent sessions in this period.</p>
      ) : (
        <>
          <ul className="metrics-legend metrics-model-legend">
            {series.map((entry, index) => {
              const model = models.find((m) => modelKey(m) === entry.key);
              return (
                <li key={entry.key}>
                  <span className={`metrics-swatch metrics-series-${String(entry.slot)}`} />
                  {entry.name}
                  {model && (
                    <span className="text-faint">{SESSION_PROVIDERS[model.provider].name}</span>
                  )}
                  <span className="text-[var(--text-muted)]">
                    {percent(tokenShares[index] ?? 0, tokenTotal)} of tokens
                  </span>
                </li>
              );
            })}
          </ul>
          <ModelTokensOverTime metrics={metrics} series={series} />
          <div className="metrics-splits">
            {SPLITS.map((split) => (
              <ShareBar key={split.label} split={split} series={series} models={models} />
            ))}
          </div>
        </>
      )}
    </section>
  );
}

/** One measure as a 100% bar, a segment per model. */
function ShareBar({
  split,
  series,
  models,
}: {
  split: Split;
  series: ModelSeries[];
  models: ModelUsage[];
}) {
  const [hovered, setHovered] = useState<number | null>(null);
  const values = totalsBySeries(series, models, split.value);
  const total = values.reduce((sum, value) => sum + value, 0);
  const shown = hovered === null ? undefined : series[hovered];
  const shownValue = hovered === null ? undefined : values[hovered];
  return (
    <figure className="metrics-chart">
      <figcaption>
        <span>{split.label}</span>
        <span className="metrics-chart-readout">
          {shown && shownValue !== undefined ? (
            <>
              <strong>{split.format(shownValue)}</strong> {shown.name} ·{" "}
              {percent(shownValue, total)}
            </>
          ) : (
            <>
              <strong>{split.format(total)}</strong> in total
            </>
          )}
        </span>
      </figcaption>
      <div
        className="metrics-share-bar"
        role="img"
        aria-label={`${split.label}: ${series.map((entry, index) => `${entry.name} ${split.format(values[index] ?? 0)}`).join(", ")}`}
        onMouseLeave={() => {
          setHovered(null);
        }}
      >
        {total === 0 ? (
          <span className="flex-1 rounded bg-[var(--surface-hover)]" />
        ) : (
          series.map(
            (entry, index) =>
              (values[index] ?? 0) > 0 && (
                <span
                  key={entry.key}
                  className={`metrics-share-segment metrics-series-${String(entry.slot)}${hovered !== null && hovered !== index ? " metrics-dimmed" : ""}`}
                  style={{ flexGrow: values[index] }}
                  onMouseEnter={() => {
                    setHovered(index);
                  }}
                />
              ),
          )
        )}
      </div>
    </figure>
  );
}

/** Tokens per hour, day, or week, stacked by model. */
function ModelTokensOverTime({ metrics, series }: { metrics: Metrics; series: ModelSeries[] }) {
  const [hovered, setHovered] = useState<number | null>(null);
  const { bucketHours } = metrics;
  const stacks = metrics.series.map((bucket) => totalsBySeries(series, bucket.models, totalTokens));
  const totals = stacks.map((stack) => stack.reduce((sum, value) => sum + value, 0));
  const max = Math.max(1, ...totals);
  const ticks: readonly [string, string, string] = [
    formatCount(max),
    formatCount(Math.round(max / 2)),
    "0",
  ];
  const shownBucket = hovered === null ? undefined : metrics.series[hovered];
  const shownStack = hovered === null ? undefined : stacks[hovered];
  return (
    <figure className="metrics-chart">
      <figcaption>
        <span>Tokens over time</span>
        <span className="metrics-chart-readout">
          {shownBucket && shownStack ? (
            <>
              <strong>{bucketLabel(shownBucket.start, bucketHours)}</strong>
              {series.map(
                (entry, index) =>
                  (shownStack[index] ?? 0) > 0 && (
                    <span key={entry.key}>
                      {" · "}
                      {entry.name} {formatCount(shownStack[index] ?? 0)}
                    </span>
                  ),
              )}
            </>
          ) : (
            "Hover a bar to see the breakdown"
          )}
        </span>
      </figcaption>
      <ChartPlot
        ticks={ticks}
        axis={<ChartAxis buckets={metrics.series} bucketHours={bucketHours} />}
      >
        <div
          className="metrics-bars"
          onMouseLeave={() => {
            setHovered(null);
          }}
        >
          {stacks.map((stack, index) => (
            <div
              key={metrics.series[index]?.start ?? index}
              className={
                hovered === index ? "metrics-bar-slot metrics-bar-slot-hovered" : "metrics-bar-slot"
              }
              onMouseEnter={() => {
                setHovered(index);
              }}
            >
              {(totals[index] ?? 0) > 0 && (
                <div
                  className="metrics-stack"
                  style={{ height: `${String(Math.max(3, ((totals[index] ?? 0) / max) * 100))}%` }}
                >
                  {series.map(
                    (entry, slot) =>
                      (stack[slot] ?? 0) > 0 && (
                        <span
                          key={entry.key}
                          className={`metrics-series-${String(entry.slot)}`}
                          style={{ flexGrow: stack[slot] }}
                        />
                      ),
                  )}
                </div>
              )}
            </div>
          ))}
        </div>
      </ChartPlot>
    </figure>
  );
}
