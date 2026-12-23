import { useRef, useState, type KeyboardEvent } from "react";

import type { Meat } from "../bindings/Meat";
import type { MeatCell } from "../bindings/MeatCell";
import type { MeatRow } from "../bindings/MeatRow";
import type { Metrics } from "../bindings/Metrics";
import { HOUR } from "../lib/format";
import {
  bucketLabel,
  CUTS,
  heatStep,
  hourLabel,
  marbling,
  MEAT_SOURCES,
  percent,
  streakLabel,
} from "../lib/metrics";

/** How much of the work was pushing buttons for agents, when, and doing what. */
export function MeatScore({ metrics }: { metrics: Metrics }) {
  const { meat } = metrics;
  return (
    <>
      <Score meat={meat} />
      {(meat.count > 0 || meat.podHours > 0) && (
        <Heatmap
          rows={meat.rows}
          rowHours={Math.max(24, metrics.bucketHours)}
          now={metrics.start + metrics.elapsedTime}
        />
      )}
      {meat.sources.length > 0 && <Sources meat={meat} />}
    </>
  );
}

function plural(count: number, unit: string): string {
  return `${count.toLocaleString()} ${unit}${count === 1 ? "" : "s"}`;
}

// ---- score, cut, and marbling bar -------------------------------------------

function Score({ meat }: { meat: Meat }) {
  const { score, streak } = meat;
  const cut = CUTS.find((entry) => entry.cut === meat.cut);
  const fills = marbling(score ?? 0);
  return (
    <section className="metrics-card">
      <h2>Meat proxy score</h2>
      <p className="text-[var(--text-muted)]">
        How much of the work was pushing buttons for agents. Higher is meatier.
      </p>
      <div className="meat-summary">
        {score === null || !cut ? (
          <div className="meat-fact">
            <strong className="meat-empty">Not enough activity</strong>
            <span>
              {meat.count} of the {meat.minimum} scored items a grade needs
            </span>
          </div>
        ) : (
          <div className="meat-fact">
            <strong className="meat-score">
              {score} <span className="meat-cut">{cut.name}</span>
            </strong>
            <span>average of {plural(meat.count, "scored item")}</span>
          </div>
        )}
        <div className="meat-fact">
          <strong>{streakLabel(streak)}</strong>
          <span>
            {streak.days === 0
              ? "a day at 80 or more starts one"
              : `${plural(streak.days, "Wagyu day")} in a row`}
          </span>
        </div>
        <div className="meat-fact">
          <strong>{plural(meat.podHours, "pod hour")}</strong>
          <span>agents ran and nobody touched anything</span>
        </div>
      </div>
      <div
        className="meat-bar"
        role="img"
        aria-label={
          score === null || !cut ? "No score yet" : `${String(score)} out of 100: ${cut.name}`
        }
      >
        {CUTS.map((entry, index) => (
          <div key={entry.cut} className="meat-bar-cut">
            <div className="meat-bar-track">
              <div
                className={`meat-bar-fill meat-heat-${String(index + 1)}`}
                style={{ width: `${String((fills[index] ?? 0) * 100)}%` }}
              />
            </div>
            <span className={entry.cut === meat.cut ? "meat-bar-current" : undefined}>
              {entry.name} <span className="meat-bar-range">{entry.range}</span>
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}

// ---- heatmap ----------------------------------------------------------------

const HOURS = Array.from({ length: 24 }, (_, hour) => hour);
/** Hours named under the heatmap. */
const NAMED_HOURS = [0, 6, 12, 18];
/** About how many rows get a label; the rest would crowd. */
const ROW_LABELS = 10;

interface Position {
  row: number;
  hour: number;
}

function cellText(cell: MeatCell): string {
  const scored =
    cell.count === 0
      ? "nothing scored"
      : `${percent(cell.points, cell.count * 100)} meat, ${plural(cell.count, "item")}`;
  return cell.podHours === 0 ? scored : `${scored}, ${plural(cell.podHours, "pod hour")}`;
}

function Heatmap({ rows, rowHours, now }: { rows: MeatRow[]; rowHours: number; now: number }) {
  const grid = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState<Position | null>(null);
  // One cell takes Tab; the arrow keys move between them.
  const [current, setCurrent] = useState<Position>({ row: 0, hour: 0 });
  const tabRow = Math.min(current.row, rows.length - 1);
  const labelEvery = Math.ceil(rows.length / ROW_LABELS);
  const label = (row: MeatRow, hour: number) =>
    `${bucketLabel(row.start, rowHours)}, ${hourLabel(hour)}`;
  const shownRow = shown === null ? undefined : rows[shown.row];
  const shownCell = shown === null ? undefined : shownRow?.hours[shown.hour];

  const move = (event: KeyboardEvent, { row, hour }: Position) => {
    const next = {
      ArrowUp: { row: row - 1, hour },
      ArrowDown: { row: row + 1, hour },
      ArrowLeft: { row, hour: hour - 1 },
      ArrowRight: { row, hour: hour + 1 },
      Home: { row, hour: 0 },
      End: { row, hour: 23 },
    }[event.key];
    if (!next || event.metaKey || event.ctrlKey || event.altKey) return;
    event.preventDefault();
    grid.current
      ?.querySelector<HTMLElement>(`[data-cell="${String(next.row)}-${String(next.hour)}"]`)
      ?.focus();
  };

  return (
    <section className="metrics-card">
      <h2>Hour by hour</h2>
      <p className="text-[var(--text-muted)]">
        {rowHours === 24 ? "Each row is a day." : "Each row is a week."} Color shows the score. A
        dot marks pod hours.
      </p>
      <figure className="metrics-chart">
        <figcaption>
          <ul className="metrics-legend">
            {CUTS.map((entry, index) => (
              <li key={entry.cut}>
                <span className={`metrics-swatch meat-heat-${String(index + 1)}`} />
                {entry.range}
              </li>
            ))}
            <li>
              <span className="metrics-swatch meat-cell-pod" />
              Pod hour
            </li>
          </ul>
          <span className="metrics-chart-readout">
            {shown && shownRow && shownCell ? (
              <>
                <strong>{label(shownRow, shown.hour)}</strong> · {cellText(shownCell)}
              </>
            ) : (
              "Hover or focus an hour for its score"
            )}
          </span>
        </figcaption>
        <div
          ref={grid}
          className={rows.length <= 7 ? "meat-heatmap meat-heatmap-roomy" : "meat-heatmap"}
          role="grid"
          aria-label="Meat proxy score by hour"
          onMouseLeave={() => {
            setShown(null);
          }}
        >
          {rows.map((row, rowIndex) => (
            <div key={row.start} role="row" className="meat-heatmap-row">
              <span role="rowheader" className="meat-heatmap-label">
                {rowIndex % labelEvery === 0 && bucketLabel(row.start, 24)}
              </span>
              {row.hours.map((cell, hour) => {
                const position = { row: rowIndex, hour };
                const step = heatStep(cell);
                const future = row.start + hour * HOUR > now;
                const show = () => {
                  setShown(position);
                };
                return (
                  <div
                    key={hour}
                    role="gridcell"
                    data-cell={`${String(rowIndex)}-${String(hour)}`}
                    tabIndex={rowIndex === tabRow && hour === current.hour ? 0 : -1}
                    aria-label={`${label(row, hour)}: ${cellText(cell)}`}
                    className={`meat-cell${step > 0 ? ` meat-heat-${String(step)}` : ""}${cell.podHours > 0 ? " meat-cell-pod" : ""}${future ? " meat-cell-future" : ""}`}
                    onMouseEnter={show}
                    onFocus={() => {
                      show();
                      setCurrent(position);
                    }}
                    onBlur={() => {
                      setShown(null);
                    }}
                    onKeyDown={(event) => {
                      move(event, position);
                    }}
                  />
                );
              })}
            </div>
          ))}
          <div className="meat-heatmap-row meat-heatmap-axis" aria-hidden="true">
            <span />
            {HOURS.map((hour) => (
              <span key={hour}>{NAMED_HOURS.includes(hour) && hourLabel(hour)}</span>
            ))}
          </div>
        </div>
      </figure>
    </section>
  );
}

// ---- what made you meat -----------------------------------------------------

function Sources({ meat }: { meat: Meat }) {
  const most = Math.max(...meat.sources.map((entry) => entry.count));
  return (
    <section className="metrics-card">
      <h2>What made you meat</h2>
      <p className="text-[var(--text-muted)]">Each item’s worth, and how many there were.</p>
      <ul className="meat-sources">
        {meat.sources.map(({ source, count }) => {
          const { name, worth } = MEAT_SOURCES[source];
          return (
            <li key={source}>
              <span>{name}</span>
              <span className="meat-source-track" aria-hidden="true">
                <span
                  className={`meat-source-bar meat-heat-${String(heatStep({ points: worth, count: 1 }))}`}
                  style={{ width: `${String((count / most) * 100)}%` }}
                />
              </span>
              <span className="meat-source-count">
                <strong>{count.toLocaleString()}</strong> at {worth}%
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
