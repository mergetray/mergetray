import {
  createContext,
  useCallback,
  useContext,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";

import {
  dropRepeatedYears,
  niceTicks,
  spaceContexts,
  timeTicks,
  tooltipDate,
} from "../lib/timeAxis";
import type { MetricsGrain } from "../bindings/MetricsGrain";
import { readStored, writeStored } from "../lib/storage";
import { Checkbox } from "./Checkbox";
import { BarChartIcon, LineChartIcon } from "./Icons";
import { SegmentedControl } from "./SegmentedControl";

type ChartView = "line" | "bar";

const VIEWS = [
  { value: "line", label: "Line", icon: <LineChartIcon /> },
  { value: "bar", label: "Bars", icon: <BarChartIcon /> },
] as const;

/** One line, set of bars, or stack layer on a chart. */
export interface ChartSeries {
  key: string;
  name: string;
  /** A CSS color, such as `var(--series-1)`. */
  color: string;
  /** The legend checkbox's check on `color`, when white wouldn't show. */
  checkColor?: string;
  /** One value per bucket. */
  values: readonly number[];
  /** The legend's total, when the plain sum isn't it: a share of time, or a
   *  period the first bucket starts before. */
  total?: string;
  /** A second line in the legend, such as the provider. */
  detail?: string;
}

interface TimeSeriesChartProps {
  title: string;
  /** The chart's accessible name, when the visible title names the whole
   *  card (such as "Models" over "Tokens over time"). Defaults to `title`. */
  label?: string;
  heading?: "h2" | "h3";
  /** A short line under the title. */
  description?: ReactNode;
  /** Controls at the end of the header, such as a grouping switch. */
  controls?: ReactNode;
  series: readonly ChartSeries[];
  /** Each bucket's start, oldest first. */
  starts: readonly number[];
  /** How the period is divided: days, weeks, months or quarters. */
  grain: MetricsGrain;
  mode: "bar" | "line" | "stacked";
  /** Formats values and totals. */
  format: (value: number) => string;
  /** Formats the y-axis labels, when they differ from values. */
  yFormat?: (value: number) => string;
  /** Fixed gridlines, such as 0–100 for a percentage. Otherwise they fit the data. */
  yTicks?: readonly number[];
  /** Keep automatic gridlines on whole numbers. */
  integer?: boolean;
}

const PLOT_HEIGHT = 180;
/** Room above the top gridline for its label. */
const PAD_TOP = 16;
/** The width a tick label needs. */
const TICK_SPACING = 44;
/** About how wide a character of a tick's second line is, at 11px: "Nov 2026"
 *  is about 50px, "2026" about 26px. */
const CONTEXT_CHAR_WIDTH = 6.5;
/** Until the plot has been measured. */
const FALLBACK_WIDTH = 640;

/** A grain's names, for the data table and the plot's keyboard hint. */
const GRAIN_NAMES: Record<MetricsGrain, { singular: string; plural: string }> = {
  day: { singular: "Day", plural: "days" },
  week: { singular: "Week", plural: "weeks" },
  month: { singular: "Month", plural: "months" },
  quarter: { singular: "Quarter", plural: "quarters" },
};

/** Bars fill their period's column, less `barSeparation`, up to these widths:
 *  a stack, or each bar of a side-by-side group. They're generous, so a few
 *  wide periods (months, quarters) get properly chunky bars. */
const MAX_BAR_WIDTH = 120;
const MAX_GROUPED_BAR_WIDTH = 56;
/** The gap between one period's bars and the next: a quarter of the column,
 *  and never under 3px, so neighbors always read as separate periods. Columns
 *  under 12px (a year by day) keep a quarter of their width as the gap. */
function barSeparation(columnWidth: number): number {
  if (columnWidth < 12) return columnWidth * 0.25;
  return Math.max(3, columnWidth * 0.25);
}

interface LegendWidths {
  /** The widest legend in the group, or 0 before any has been measured. */
  width: number;
  /** A chart's legend at its natural width, or null when it goes away. */
  report: (id: string, width: number | null) => void;
}

const LegendWidthContext = createContext<LegendWidths | null>(null);

/** Gives every chart inside it the same legend column width: the widest. */
export function ChartLegendGroup({ children }: { children: ReactNode }) {
  const [widths, setWidths] = useState<ReadonlyMap<string, number>>(() => new Map());
  const report = useCallback((id: string, width: number | null) => {
    setWidths((before) => {
      if ((before.get(id) ?? null) === width) return before;
      const after = new Map(before);
      if (width === null) after.delete(id);
      else after.set(id, width);
      return after;
    });
  }, []);
  const width = Math.max(0, ...widths.values());
  const value = useMemo(() => ({ width, report }), [width, report]);
  // The width goes on a box that doesn't affect layout, so anything inside
  // can line up with the plots, such as the Models card's share bars.
  const style: CSSProperties & { "--legend-width"?: string } =
    width > 0 ? { "--legend-width": `${String(width)}px` } : {};
  return (
    <LegendWidthContext.Provider value={value}>
      <div className="metrics-chart-group" style={style}>
        {children}
      </div>
    </LegendWidthContext.Provider>
  );
}

/** A time series chart: a legend with each series' total, a plot with dated
 *  ticks, and a tooltip for the hovered or focused bucket. */
export function TimeSeriesChart({
  title,
  label = title,
  heading: Heading = "h2",
  description,
  controls,
  series,
  starts,
  grain,
  mode: defaultMode,
  format,
  yFormat = format,
  yTicks,
  integer = false,
}: TimeSeriesChartProps) {
  // Line or bars, as the person last picked for this chart. Bars keep the
  // chart's own kind: stacked for a stacked chart, side by side otherwise.
  const viewKey = `mergetray.chartView.${label}`;
  const [view, setView] = useState<ChartView>(() => {
    const stored = readStored(viewKey);
    if (stored === "line" || stored === "bar") return stored;
    return defaultMode === "line" ? "line" : "bar";
  });
  let mode: TimeSeriesChartProps["mode"] = "line";
  if (view === "bar") mode = defaultMode === "stacked" ? "stacked" : "bar";
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set());
  const [emphasized, setEmphasized] = useState<string | null>(null);
  const [active, setActive] = useState<number | null>(null);
  /** The plot has focus and the keyboard drives it, so the tooltip stays
   *  when the mouse leaves. A click focuses the plot too, but doesn't pin it. */
  const [keyboard, setKeyboard] = useState(false);
  const [measured, setMeasured] = useState(0);
  const plotRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLUListElement>(null);
  const pointerDown = useRef(false);
  const legendWidths = useContext(LegendWidthContext);
  const report = legendWidths?.report;
  const chartId = useId();

  useLayoutEffect(() => {
    const element = plotRef.current;
    if (!element) return;
    setMeasured(element.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      setMeasured(element.clientWidth);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  const shownSeries = series.filter((entry) => !hidden.has(entry.key));
  const visible = shownSeries.length > 0 ? shownSeries : series;
  const count = starts.length;
  const width = measured > 0 ? measured : FALLBACK_WIDTH;

  const peaks = starts.map((_, index) =>
    mode === "stacked"
      ? visible.reduce((sum, entry) => sum + (entry.values[index] ?? 0), 0)
      : Math.max(0, ...visible.map((entry) => entry.values[index] ?? 0)),
  );
  const gridlines = yTicks ?? niceTicks(Math.max(0, ...peaks), { integer });
  const top = gridlines[gridlines.length - 1] ?? 1;
  const labels = gridlines.map(yFormat);
  const gutter = Math.max(...labels.map((label) => label.length)) * 6.5 + 10;
  const columnWidth = count === 0 ? 0 : Math.max(0, width - gutter) / count;
  const baseline = PAD_TOP + PLOT_HEIGHT;
  const y = (value: number) => baseline - (Math.min(value, top) / (top || 1)) * PLOT_HEIGHT;
  const columnLeft = (index: number) => gutter + index * columnWidth;
  const center = (index: number) => columnLeft(index) + columnWidth / 2;
  const ticks = dropRepeatedYears(
    spaceContexts(
      timeTicks(starts, grain, Math.max(2, (width - gutter) / TICK_SPACING)),
      columnWidth,
      CONTEXT_CHAR_WIDTH,
    ),
  );

  const legend = (
    <ul ref={legendRef} className="metrics-chart-legend" aria-label={`${label} series`}>
      {series.map((entry) => {
        const checked = !hidden.has(entry.key) || shownSeries.length === 0;
        const only = checked && visible.length === 1;
        const total = entry.total ?? format(sum(entry.values));
        return (
          <li
            key={entry.key}
            className={emphasized === entry.key ? "metrics-chart-legend-emphasized" : undefined}
            onMouseEnter={() => {
              setEmphasized(entry.key);
            }}
            onMouseLeave={() => {
              setEmphasized(null);
            }}
            // Focusing a series' checkbox emphasizes it too, so keyboard users
            // can bring a stacked series down to the baseline.
            onFocus={() => {
              setEmphasized(entry.key);
            }}
            onBlur={() => {
              setEmphasized(null);
            }}
          >
            {series.length === 1 ? (
              // Laid out like a compact Checkbox, with a filled mark in place
              // of the box, so a lone series lines up with the other charts.
              <span className="metrics-chart-legend-name">
                <span
                  className="metrics-chart-legend-mark"
                  style={{ background: entry.color }}
                  aria-hidden="true"
                />
                <span className="min-w-0">
                  <span className="metrics-chart-legend-label">{entry.name}</span>
                  {entry.detail !== undefined && (
                    <span className="metrics-chart-legend-detail">{entry.detail}</span>
                  )}
                </span>
              </span>
            ) : (
              <Checkbox
                compact
                color={entry.color}
                {...(entry.checkColor === undefined ? {} : { checkColor: entry.checkColor })}
                label={entry.name}
                {...(entry.detail === undefined ? {} : { description: entry.detail })}
                checked={checked}
                disabled={only}
                onChange={(next) => {
                  setHidden((before) => {
                    const after = new Set(before);
                    if (next) after.delete(entry.key);
                    else after.add(entry.key);
                    return after;
                  });
                }}
              />
            )}
            <strong className="metrics-chart-legend-total">{total}</strong>
          </li>
        );
      })}
    </ul>
  );

  // Report the legend's natural width to the group, so every chart's legend
  // column can match the widest. Measured only when its text changes.
  const legendText = series
    .map((entry) => [entry.name, entry.detail ?? "", entry.total ?? format(sum(entry.values))])
    .flat()
    .join("\n");
  useLayoutEffect(() => {
    const element = legendRef.current;
    if (!element || !report) return;
    const before = element.style.width;
    element.style.width = "max-content";
    const natural = Math.ceil(element.getBoundingClientRect().width);
    element.style.width = before;
    report(chartId, natural > 0 ? natural : null);
  }, [report, chartId, legendText]);
  useLayoutEffect(
    () => () => {
      report?.(chartId, null);
    },
    [report, chartId],
  );

  const fadeOthers = (key: string) => emphasized !== null && emphasized !== key;
  const columnFaded = (index: number) => mode !== "line" && active !== null && active !== index;

  function bars(): ReactNode {
    const groupWidth = Math.max(
      1,
      Math.min(
        columnWidth - barSeparation(columnWidth),
        mode === "stacked" ? MAX_BAR_WIDTH : MAX_GROUPED_BAR_WIDTH * visible.length,
      ),
    );
    const gap = visible.length > 1 ? Math.min(2, groupWidth * 0.1) : 0;
    const barWidth =
      mode === "stacked"
        ? groupWidth
        : Math.max(1, (groupWidth - gap * (visible.length - 1)) / visible.length);
    const radius = Math.min(3, barWidth / 3);
    return starts.map((start, index) => {
      const left = center(index) - groupWidth / 2;
      // Stacks put the largest value at the bottom and the smallest on top.
      // Ties keep the series order (the sort is stable). A series hovered in
      // the legend moves to the bottom, so its bars stand on the baseline and
      // their heights are easy to compare.
      const order =
        mode === "stacked"
          ? [...visible].sort(
              (a, b) =>
                Number(b.key === emphasized) - Number(a.key === emphasized) ||
                (b.values[index] ?? 0) - (a.values[index] ?? 0),
            )
          : visible;
      let stacked = 0;
      const layers = order.map((entry, position) => {
        const value = entry.values[index] ?? 0;
        if (value <= 0) return null;
        const from = mode === "stacked" ? stacked : 0;
        stacked += value;
        const isTop =
          mode !== "stacked" ||
          order.slice(position + 1).every((above) => (above.values[index] ?? 0) <= 0);
        const x = mode === "stacked" ? left : left + position * (barWidth + gap);
        const y1 = y(from + value);
        // Keep a sliver visible for values too small to see.
        const height = Math.max(mode === "stacked" ? 0.5 : 2, y(from) - y1 - (from > 0 ? 1 : 0));
        return (
          <path
            key={entry.key}
            data-series={entry.key}
            d={topRounded(
              x,
              y(from) - (from > 0 ? 1 : 0) - height,
              barWidth,
              height,
              isTop ? radius : 0,
            )}
            fill={entry.color}
            className={fadeOthers(entry.key) ? "metrics-chart-faded" : undefined}
          />
        );
      });
      return (
        <g key={start} className={columnFaded(index) ? "metrics-chart-faded" : undefined}>
          {layers}
        </g>
      );
    });
  }

  /** Each series' fill gradient: its color at the top of the plot, fading to
   *  nothing at the baseline. In user space, so every fill fades the same. */
  const gradientId = (key: string) =>
    `metrics-fill-${chartId.replace(/[^\w-]/g, "")}-${key.replace(/[^\w-]/g, "")}`;

  function lines(): ReactNode {
    const paths = visible.map((entry) => {
      const points = starts.map(
        (_, index) => `${String(center(index))},${String(y(entry.values[index] ?? 0))}`,
      );
      return { entry, line: `M${points.join("L")}` };
    });
    const faded = (key: string) => (fadeOthers(key) ? "metrics-chart-faded" : undefined);
    return (
      <>
        <defs>
          {visible.map((entry) => (
            <linearGradient
              key={entry.key}
              id={gradientId(entry.key)}
              gradientUnits="userSpaceOnUse"
              x1={0}
              x2={0}
              y1={PAD_TOP}
              y2={baseline}
            >
              <stop offset="0%" stopColor={entry.color} stopOpacity={0.22} />
              <stop offset="100%" stopColor={entry.color} stopOpacity={0} />
            </linearGradient>
          ))}
        </defs>
        {/* Every fill under every line, so no fill veils another series' line. */}
        {count > 1 &&
          paths.map(({ entry, line }) => (
            <path
              key={entry.key}
              className={`metrics-chart-area${fadeOthers(entry.key) ? " metrics-chart-faded" : ""}`}
              d={`${line}L${String(center(count - 1))},${String(baseline)}L${String(center(0))},${String(baseline)}Z`}
              fill={`url(#${gradientId(entry.key)})`}
            />
          ))}
        {paths.map(({ entry, line }) => (
          <g key={entry.key} className={faded(entry.key)}>
            <path
              data-series={entry.key}
              d={line}
              fill="none"
              stroke={entry.color}
              strokeWidth={2}
              strokeLinejoin="round"
              strokeLinecap="round"
            />
            {count === 1 && (
              <circle cx={center(0)} cy={y(entry.values[0] ?? 0)} r={3} fill={entry.color} />
            )}
          </g>
        ))}
      </>
    );
  }

  function indexAt(event: MouseEvent<HTMLDivElement>): number | null {
    if (count === 0 || columnWidth === 0) return null;
    const left = event.currentTarget.getBoundingClientRect().left;
    const index = Math.floor((event.clientX - left - gutter) / columnWidth);
    return Math.min(count - 1, Math.max(0, index));
  }

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (count === 0) return;
    const current = active ?? count - 1;
    let next: number;
    switch (event.key) {
      case "ArrowLeft":
        next = Math.max(0, current - 1);
        break;
      case "ArrowRight":
        next = Math.min(count - 1, current + 1);
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = count - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    setKeyboard(true);
    setActive(next);
  }

  const activeStart = active === null ? undefined : starts[active];
  const summary = (index: number) =>
    visible.map((entry) => `${entry.name} ${format(entry.values[index] ?? 0)}`).join(", ");
  const unit = GRAIN_NAMES[grain].plural;

  let tooltip: ReactNode = null;
  if (active !== null && activeStart !== undefined) {
    const onRight = center(active) < width * 0.6;
    const style: CSSProperties = onRight
      ? { left: columnLeft(active) + columnWidth + 8 }
      : { right: width - columnLeft(active) + 8 };
    const stackTotal = visible.reduce((sum, entry) => sum + (entry.values[active] ?? 0), 0);
    tooltip = (
      <div className="metrics-chart-tooltip" style={style} aria-hidden="true">
        <div className="metrics-chart-tooltip-date">{tooltipDate(activeStart, grain)}</div>
        <ul>
          {visible.map((entry) => (
            <li key={entry.key}>
              <span className="metrics-chart-swatch" style={{ background: entry.color }} />
              <span className="metrics-chart-tooltip-name">{entry.name}</span>
              <strong>{format(entry.values[active] ?? 0)}</strong>
            </li>
          ))}
          {mode === "stacked" && visible.length > 1 && (
            <li className="metrics-chart-tooltip-total">
              <span className="metrics-chart-tooltip-name">Total</span>
              <strong>{format(stackTotal)}</strong>
            </li>
          )}
        </ul>
      </div>
    );
  }

  return (
    <figure className="metrics-chart metrics-chart-side">
      <header className="metrics-chart-header">
        <div className="metrics-chart-head">
          <Heading className="metrics-chart-title">{title}</Heading>
          <div className="metrics-chart-controls">
            {controls}
            <SegmentedControl
              label={`${label} chart type`}
              value={view}
              options={VIEWS}
              size="standard"
              iconOnly
              onChange={(next) => {
                setView(next);
                writeStored(viewKey, next);
              }}
            />
          </div>
        </div>
        {description !== undefined && <p className="metrics-chart-description">{description}</p>}
      </header>
      <div className="metrics-chart-body">
        {legend}
        <div
          ref={plotRef}
          className="metrics-chart-plot"
          role="group"
          tabIndex={0}
          aria-label={`${label}. Use the arrow keys to move between ${unit}.`}
          onKeyDown={onKeyDown}
          onMouseDown={() => {
            pointerDown.current = true;
            setKeyboard(false);
          }}
          onFocus={() => {
            const fromPointer = pointerDown.current;
            pointerDown.current = false;
            if (fromPointer) return;
            setKeyboard(true);
            setActive((before) => before ?? (count > 0 ? count - 1 : null));
          }}
          onBlur={() => {
            pointerDown.current = false;
            setKeyboard(false);
            setActive(null);
          }}
          onMouseMove={(event) => {
            setActive(indexAt(event));
          }}
          onMouseLeave={() => {
            if (!keyboard) setActive(null);
          }}
        >
          <svg className="metrics-chart-svg" width={width} height={baseline + 1} aria-hidden="true">
            {active !== null && mode !== "line" && (
              <rect
                className="metrics-chart-band"
                x={columnLeft(active)}
                y={PAD_TOP - 4}
                width={columnWidth}
                height={PLOT_HEIGHT + 4}
                rx={4}
              />
            )}
            {gridlines.map((value, index) => (
              <g key={value}>
                <line
                  className={index === 0 ? "metrics-chart-baseline" : "metrics-chart-gridline"}
                  x1={0}
                  x2={width}
                  y1={Math.round(y(value)) + 0.5}
                  y2={Math.round(y(value)) + 0.5}
                />
                <text className="metrics-chart-y-label" x={0} y={Math.round(y(value)) - 4}>
                  {labels[index]}
                </text>
              </g>
            ))}
            {mode === "line" ? lines() : bars()}
            {active !== null && mode === "line" && (
              <g>
                <line
                  className="metrics-chart-rule"
                  x1={center(active)}
                  x2={center(active)}
                  y1={PAD_TOP}
                  y2={baseline}
                />
                {visible.map((entry) => (
                  <circle
                    key={entry.key}
                    className="metrics-chart-point"
                    cx={center(active)}
                    cy={y(entry.values[active] ?? 0)}
                    r={4}
                    stroke={entry.color}
                  />
                ))}
              </g>
            )}
          </svg>
          <div className="metrics-chart-axis" aria-hidden="true">
            {ticks.map((tick) => {
              const x = center(tick.index);
              const edge = Math.max(22, columnWidth / 2);
              let align = "";
              if (x - gutter < edge && tick.context !== undefined)
                align = " metrics-chart-tick-start";
              else if (width - x < edge) align = " metrics-chart-tick-end";
              return (
                <span key={tick.index} className={`metrics-chart-tick${align}`} style={{ left: x }}>
                  <span>{tick.label}</span>
                  {tick.context !== undefined && (
                    <span className="metrics-chart-tick-context">{tick.context}</span>
                  )}
                </span>
              );
            })}
          </div>
          {tooltip}
          <span className="sr-only" aria-live="polite">
            {keyboard && active !== null && activeStart !== undefined
              ? `${tooltipDate(activeStart, grain)}: ${summary(active)}`
              : ""}
          </span>
        </div>
      </div>
      <table className="sr-only">
        <caption>{label}</caption>
        <thead>
          <tr>
            <th scope="col">{GRAIN_NAMES[grain].singular}</th>
            {visible.map((entry) => (
              <th key={entry.key} scope="col">
                {entry.name}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {starts.map((start, index) => (
            <tr key={start}>
              <th scope="row">{tooltipDate(start, grain)}</th>
              {visible.map((entry) => (
                <td key={entry.key}>{format(entry.values[index] ?? 0)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </figure>
  );
}

function sum(values: readonly number[]): number {
  return values.reduce((total, value) => total + value, 0);
}

/** A bar with rounded top corners. */
function topRounded(x: number, y: number, width: number, height: number, radius: number): string {
  const r = Math.max(0, Math.min(radius, width / 2, height));
  const right = x + width;
  const bottom = y + height;
  if (r === 0)
    return `M${String(x)},${String(bottom)}V${String(y)}H${String(right)}V${String(bottom)}Z`;
  return [
    `M${String(x)},${String(bottom)}`,
    `V${String(y + r)}`,
    `Q${String(x)},${String(y)} ${String(x + r)},${String(y)}`,
    `H${String(right - r)}`,
    `Q${String(right)},${String(y)} ${String(right)},${String(y + r)}`,
    `V${String(bottom)}`,
    "Z",
  ].join("");
}
