import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useState, type ReactNode } from "react";

import { apiErrorOf } from "../api";
import { useMetrics } from "../api/queries";
import type { Insight } from "../bindings/Insight";
import type { Metrics } from "../bindings/Metrics";
import type { MetricsGrain } from "../bindings/MetricsGrain";
import type { ModelUsage } from "../bindings/ModelUsage";
import {
  chartModels,
  countChange,
  durationChange,
  formatCount,
  formatDuration,
  grainFor,
  grainsFor,
  insightParts,
  modelKey,
  modelSeries,
  percent,
  scaleColors,
  SERIES_CHECK,
  seriesColors,
  seriesKeyOf,
  type Change,
  type ModelSeries,
} from "../lib/metrics";
import { readStored, writeStored } from "../lib/storage";
import { ErrorNotice } from "./ErrorNotice";
import { ArrowDownIcon, ArrowUpIcon, CheckIcon, FlatIcon, LightbulbIcon } from "./Icons";
import { SegmentedControl } from "./SegmentedControl";
import { Select } from "./Select";
import { ChartLegendGroup, TimeSeriesChart } from "./TimeSeriesChart";
import { useScrolledHead } from "./useScrolledHead";

/** Rolling periods ending today, named exactly: "Year" read as year-to-date. */
const RANGES = [
  { days: 7, label: "Last 7 days" },
  { days: 30, label: "Last 30 days" },
  { days: 90, label: "Last 90 days" },
  { days: 365, label: "Last 365 days" },
] as const;

const GRAIN_LABELS: Record<MetricsGrain, string> = {
  day: "By day",
  week: "By week",
  month: "By month",
  quarter: "By quarter",
};

function isGrain(value: string | null): value is MetricsGrain {
  return value !== null && Object.hasOwn(GRAIN_LABELS, value);
}

const RANGE_KEY = "mergetray.metricsDays";
const GRAIN_KEY = "mergetray.metricsGrain";

function loadDays(): number {
  const stored = Number(readStored(RANGE_KEY));
  return RANGES.some((range) => range.days === stored) ? stored : 30;
}

/** The grain the person picked, or null to follow the period. */
function loadGrain(): MetricsGrain | null {
  const stored = readStored(GRAIN_KEY);
  return isGrain(stored) ? stored : null;
}

/** How work moved over a period and what the agents used. */
export function MetricsView({ chrome = null }: { chrome?: ReactNode }) {
  const [days, setDays] = useState(loadDays);
  const [chosenGrain, setChosenGrain] = useState(loadGrain);
  const grains = grainsFor(days);
  const grain = grainFor(days, chosenGrain);
  const metrics = useMetrics(days, grain);
  const head = useScrolledHead();

  return (
    <div className="main-content metrics-view">
      <div ref={head} className="sticky-head metrics-sticky-head">
        <header className="metrics-header" data-tauri-drag-region>
          <div className="page-title-with-chrome">
            {chrome}
            <h1 className="stream-title">Metrics</h1>
          </div>
          <div className="metrics-header-controls">
            <Select
              label="Period"
              value={String(days)}
              options={RANGES.map((range) => ({ value: String(range.days), label: range.label }))}
              onChange={(next) => {
                setDays(Number(next));
                writeStored(RANGE_KEY, next);
              }}
            />
            <Select
              label="Show by"
              value={grain}
              options={grains.map((value) => ({ value, label: GRAIN_LABELS[value] }))}
              // 7 days only go by day: a week would be a single bar.
              disabled={grains.length < 2}
              onChange={(next) => {
                if (!isGrain(next)) return;
                setChosenGrain(next);
                writeStored(GRAIN_KEY, next);
              }}
            />
          </div>
        </header>
      </div>
      {metrics.error !== null && <ErrorNotice error={apiErrorOf(metrics.error)} />}
      {metrics.data && (
        <>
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
          <ChartLegendGroup>
            <AgentRunning metrics={metrics.data} />
            <Output metrics={metrics.data} />
            <Models metrics={metrics.data} />
          </ChartLegendGroup>
        </>
      )}
    </div>
  );
}

// ---- headline ---------------------------------------------------------------

function Headline({ metrics }: { metrics: Metrics }) {
  const { current, previous } = metrics;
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
        change={durationChange(current.medianTimeToFinish, previous.medianTimeToFinish)}
        note="median, start to done"
      />
      <Tile
        label="Pull requests merged"
        value={String(current.pullRequestsMerged)}
        change={countChange(current.pullRequestsMerged, previous.pullRequestsMerged)}
      />
      <Tile
        label="Time to merge"
        value={
          metrics.flow.medianTimeToMerge === null
            ? "—"
            : formatDuration(metrics.flow.medianTimeToMerge)
        }
        note="median, pull request to merge"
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

const DIRECTION_ICONS = {
  up: ArrowUpIcon,
  down: ArrowDownIcon,
  flat: FlatIcon,
} as const;

/** A figure's number, large, with any unit after it set smaller: "2.6" then
 *  "days", "34" then "%". A value with no leading number ("<1 min", "—")
 *  stays whole. */
function TileValue({ value }: { value: string }) {
  const match = /^([\d.,]+)\s*(\D.*)?$/.exec(value);
  const number = match?.[1];
  const unit = match?.[2];
  return (
    <strong className="metrics-tile-value">
      {number === undefined ? (
        value
      ) : (
        <>
          {number}
          {unit !== undefined && <span className="metrics-tile-unit">{unit}</span>}
        </>
      )}
    </strong>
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
  change?: Change | null;
  note?: string;
  /** More isn't better or worse (tokens), so the change isn't colored. */
  neutralChange?: boolean;
}) {
  let tone = "neutral";
  if (change?.good != null && !neutralChange) tone = change.good ? "good" : "bad";
  const Arrow = change ? DIRECTION_ICONS[change.direction] : null;
  return (
    <div className="metrics-tile">
      <span className="metrics-tile-label">{label}</span>
      <TileValue value={value} />
      {change && Arrow && (
        <span className="metrics-tile-change">
          {/* The badge and its caption are what sighted people read; a
              screen reader hears the whole comparison once. */}
          <span className={`metrics-delta metrics-delta-${tone}`} aria-hidden="true">
            <Arrow />
            {change.direction === "flat" ? "No change" : change.amount}
          </span>
          <span className="metrics-tile-compare" aria-hidden="true">
            vs. previous period
          </span>
          <span className="sr-only">{change.text}</span>
        </span>
      )}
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
  const Icon = tone === "good" ? CheckIcon : LightbulbIcon;
  return (
    <section className={`metrics-card metrics-insights metrics-insights-${tone}`}>
      <header className="metrics-insights-head">
        <span className="metrics-insights-icon" aria-hidden="true">
          <Icon />
        </span>
        <h2>{title}</h2>
        {insights.length > 0 && <span className="metrics-insights-count">{insights.length}</span>}
      </header>
      {insights.length === 0 ? (
        <p className="metrics-insights-empty">{empty}</p>
      ) : (
        <ul>
          {insights.map((insight) => {
            const { lead, rest } = insightParts(insight.text);
            return (
              <li key={insight.id}>
                <span className="metrics-insights-lead">{lead}</span>
                {rest !== "" && <span className="metrics-insights-rest">{rest}</span>}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

// ---- time series -----------------------------------------------------------

function startsOf(metrics: Metrics): number[] {
  return metrics.series.map((bucket) => bucket.start);
}

function AgentRunning({ metrics }: { metrics: Metrics }) {
  return (
    <section className="metrics-card">
      <TimeSeriesChart
        title="Time with an agent running"
        mode="line"
        starts={startsOf(metrics)}
        grain={metrics.grain}
        format={(value) => percent(value, 100)}
        yTicks={[0, 25, 50, 75, 100]}
        series={[
          {
            key: "agent-running",
            name: "Of elapsed time",
            color: scaleColors(1)[0] ?? "var(--plasma-1)",
            values: metrics.series.map((bucket) =>
              bucket.elapsedTime === 0 ? 0 : (bucket.agentRunningTime / bucket.elapsedTime) * 100,
            ),
            total: percent(metrics.agentRunningTime, metrics.elapsedTime),
          },
        ]}
      />
    </section>
  );
}

function Output({ metrics }: { metrics: Metrics }) {
  const [finished, merged] = scaleColors(2);
  return (
    <section className="metrics-card">
      <TimeSeriesChart
        title="Output"
        mode="bar"
        integer
        starts={startsOf(metrics)}
        grain={metrics.grain}
        format={String}
        series={[
          {
            key: "streams-finished",
            name: "Streams finished",
            color: finished ?? "var(--plasma-1)",
            checkColor: SERIES_CHECK,
            values: metrics.series.map((bucket) => bucket.totals.streamsFinished),
            total: String(metrics.current.streamsFinished),
          },
          {
            key: "pull-requests-merged",
            name: "PRs merged",
            color: merged ?? "var(--plasma-5)",
            checkColor: SERIES_CHECK,
            values: metrics.series.map((bucket) => bucket.totals.pullRequestsMerged),
            total: String(metrics.current.pullRequestsMerged),
          },
        ]}
      />
    </section>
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
  // Series cover every model the chart draws, so none of its tokens go
  // missing; one used only before the period starts has a total of 0.
  const drawn = chartModels(models, metrics.series);
  const series = modelSeries(drawn, grouping === "provider");
  const colors = seriesColors(series);
  const stacks = metrics.series.map((bucket) => totalsBySeries(series, bucket.models, totalTokens));
  // The period's own totals: the series can start before the period does.
  const totals = totalsBySeries(series, models, totalTokens);
  const groupingControl = (
    <SegmentedControl
      label="Group model usage"
      value={grouping}
      onChange={setGrouping}
      options={[
        { value: "provider", label: "Provider" },
        { value: "model", label: "Model" },
      ]}
      size="standard"
    />
  );
  let tokenNote: string | null = null;
  if (tokensSince === null)
    tokenNote = "No token counts yet. They're recorded for sessions from this version on.";
  else if (tokensSince > start)
    tokenNote = `Token counts start ${new Date(tokensSince).toLocaleDateString()}; earlier sessions have none.`;

  if (models.length === 0)
    return (
      <section className="metrics-card metrics-models">
        <h2>Models</h2>
        {tokenNote !== null && <p className="text-[var(--text-muted)]">{tokenNote}</p>}
        <p className="text-[var(--text-muted)]">No agent sessions in this period.</p>
      </section>
    );

  return (
    <section className="metrics-card metrics-models">
      {/* The chart's header is the card's: "Models", the grouping switch, and
          a note when token counts don't cover the whole period. */}
      <TimeSeriesChart
        title="Models"
        label="Tokens over time"
        {...(tokenNote === null ? {} : { description: tokenNote })}
        controls={groupingControl}
        mode="stacked"
        integer
        starts={startsOf(metrics)}
        grain={metrics.grain}
        format={formatCount}
        series={series.map((entry, index) => {
          const model = drawn.find((m) => modelKey(m) === entry.key);
          return {
            key: entry.key,
            name: entry.name,
            color: colors[index] ?? "var(--series-other)",
            checkColor: SERIES_CHECK,
            values: stacks.map((stack) => stack[index] ?? 0),
            total: formatCount(totals[index] ?? 0),
            ...(model ? { detail: SESSION_PROVIDERS[model.provider].name } : {}),
          };
        })}
      />
      <div className="metrics-splits">
        {SPLITS.map((split) => (
          <ShareBar
            key={split.label}
            split={split}
            series={series}
            colors={colors}
            models={models}
          />
        ))}
      </div>
    </section>
  );
}

/** One measure as a 100% bar, a segment per model. */
function ShareBar({
  split,
  series,
  colors,
  models,
}: {
  split: Split;
  series: ModelSeries[];
  /** Each series' color, as the chart above uses it. */
  colors: readonly string[];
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
                  className={`metrics-share-segment${hovered !== null && hovered !== index ? " metrics-dimmed" : ""}`}
                  style={{
                    flexGrow: values[index],
                    background: colors[index] ?? "var(--series-other)",
                  }}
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
