// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ChartLegendGroup, TimeSeriesChart, type ChartSeries } from "./TimeSeriesChart";

const STARTS = [0, 1, 2].map((day) => new Date(2026, 0, 30 + day).getTime());

const FINISHED: ChartSeries = {
  key: "finished",
  name: "Streams finished",
  color: "var(--series-1)",
  values: [1, 2, 3],
};
const MERGED: ChartSeries = {
  key: "merged",
  name: "PRs merged",
  color: "var(--series-2)",
  values: [4, 5, 6],
};
const SERIES: ChartSeries[] = [FINISHED, MERGED];

let root: Root;
let host: HTMLDivElement;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  document.body.replaceChildren();
  vi.unstubAllGlobals();
});

function render(props: Partial<ComponentProps<typeof TimeSeriesChart>> = {}) {
  act(() => {
    root.render(
      <TimeSeriesChart
        title="Output"
        series={SERIES}
        starts={STARTS}
        grain="day"
        mode="bar"
        format={String}
        {...props}
      />,
    );
  });
}

function checkbox(name: string): HTMLElement {
  const found = [...host.querySelectorAll<HTMLElement>('[role="checkbox"]')].find((box) =>
    box.closest("li")?.textContent.includes(name),
  );
  if (!found) throw new Error(`No checkbox for ${name}`);
  return found;
}

function plot(): HTMLElement {
  const found = host.querySelector<HTMLElement>('[role="group"]');
  if (!found) throw new Error("No plot");
  return found;
}

function press(key: string) {
  act(() => {
    plot().dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
  });
}

function hover(clientX: number) {
  act(() => {
    plot().dispatchEvent(new MouseEvent("mousemove", { clientX, bubbles: true }));
  });
}

function leave() {
  act(() => {
    plot().dispatchEvent(
      new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }),
    );
  });
}

function tooltip(): string | null {
  return host.querySelector(".metrics-chart-tooltip")?.textContent ?? null;
}

function legendRows(): (string | null)[] {
  return [...host.querySelectorAll(".metrics-chart-legend li")].map((row) => row.textContent);
}

describe("bars", () => {
  beforeEach(() => {
    render();
  });

  it("shows each series' total for the period in the legend", () => {
    expect(legendRows()).toEqual(["Streams finished6", "PRs merged15"]);
  });

  it("hides an unchecked series and keeps the last one checked", () => {
    expect(host.querySelectorAll('[data-series="finished"]')).toHaveLength(3);
    act(() => {
      checkbox("Streams finished").click();
    });
    expect(checkbox("Streams finished").getAttribute("aria-checked")).toBe("false");
    expect(host.querySelectorAll('[data-series="finished"]')).toHaveLength(0);
    expect(host.querySelectorAll('[data-series="merged"]')).toHaveLength(3);

    act(() => {
      checkbox("PRs merged").click();
    });
    expect(checkbox("PRs merged").getAttribute("aria-checked")).toBe("true");
    expect(host.querySelectorAll('[data-series="merged"]')).toHaveLength(3);
  });

  it("is one tab stop, and arrow keys move the tooltip", () => {
    const stops = [...plot().querySelectorAll("[tabindex]")].filter(
      (element) => element.getAttribute("tabindex") !== "-1",
    );
    expect(stops).toHaveLength(0);
    expect(plot().tabIndex).toBe(0);

    expect(tooltip()).toBeNull();
    act(() => {
      plot().focus();
    });
    expect(tooltip()).toContain("Sun, Feb 1, 2026");
    expect(tooltip()).toContain("Streams finished3");
    expect(tooltip()).toContain("PRs merged6");

    press("ArrowLeft");
    expect(tooltip()).toContain("Sat, Jan 31, 2026");
    press("Home");
    expect(tooltip()).toContain("Fri, Jan 30, 2026");
    press("ArrowLeft");
    expect(tooltip()).toContain("Fri, Jan 30, 2026");
    press("End");
    expect(tooltip()).toContain("Sun, Feb 1, 2026");

    // Keyboard focus keeps the tooltip when the mouse passes through.
    hover(1);
    leave();
    expect(tooltip()).toContain("Fri, Jan 30, 2026");

    act(() => {
      plot().blur();
    });
    expect(tooltip()).toBeNull();
  });

  it("shows the hovered bucket and clears it when the mouse leaves", () => {
    hover(1);
    expect(tooltip()).toContain("Fri, Jan 30, 2026");
    expect(host.querySelector(".metrics-chart-band")).not.toBeNull();
    hover(639);
    expect(tooltip()).toContain("Sun, Feb 1, 2026");
    leave();
    expect(tooltip()).toBeNull();
    expect(host.querySelector(".metrics-chart-band")).toBeNull();
  });

  it("doesn't pin the tooltip after a click focuses the plot", () => {
    act(() => {
      plot().dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
      plot().focus();
    });
    expect(tooltip()).toBeNull();
    hover(1);
    expect(tooltip()).toContain("Fri, Jan 30, 2026");
    leave();
    expect(tooltip()).toBeNull();

    // A key press after the click hands the plot to the keyboard.
    press("End");
    leave();
    expect(tooltip()).toContain("Sun, Feb 1, 2026");
  });

  it("puts the month under the first tick and where it changes, with the year only first", () => {
    const ticks = [...host.querySelectorAll(".metrics-chart-tick")].map((tick) => tick.textContent);
    expect(ticks).toEqual(["30Jan 2026", "31", "1Feb"]);
  });
});

/** Each column's series keys, bottom of the stack first. */
function stackOrder(): string[][] {
  return [...host.querySelectorAll("svg g")]
    .filter((group) => group.querySelector("[data-series]") !== null)
    .map((group) =>
      [...group.querySelectorAll("[data-series]")].map(
        (layer) => layer.getAttribute("data-series") ?? "",
      ),
    );
}

it("switches between bars and a line, and remembers it", () => {
  render({ mode: "stacked" });
  const lineButton = host.querySelector<HTMLElement>('[aria-label="Line"]');
  const barsButton = host.querySelector<HTMLElement>('[aria-label="Bars"]');
  expect(barsButton?.getAttribute("aria-checked")).toBe("true");
  expect(host.querySelectorAll('[data-series="finished"]')).toHaveLength(3);

  act(() => {
    lineButton?.click();
  });
  // One line per series, and no bars.
  expect(host.querySelectorAll('[data-series="finished"]')).toHaveLength(1);
  expect(host.querySelector('path[data-series="finished"]')?.getAttribute("fill")).toBe("none");
  // Every series gets a fill that fades from its color to the baseline.
  const fills = [...host.querySelectorAll(".metrics-chart-area")];
  expect(fills).toHaveLength(2);
  for (const fill of fills) {
    const id = /^url\(#(.+)\)$/.exec(fill.getAttribute("fill") ?? "")?.[1] ?? "";
    const stops = host.querySelectorAll(`[id="${id}"] stop`);
    expect([...stops].map((stop) => stop.getAttribute("stop-opacity"))).toEqual(["0.22", "0"]);
  }
  expect(localStorage.getItem("mergetray.chartView.Output")).toBe("line");

  // A fresh chart starts where the person left it.
  act(() => {
    root.unmount();
  });
  root = createRoot(host);
  render({ mode: "stacked" });
  expect(host.querySelector('[aria-label="Line"]')?.getAttribute("aria-checked")).toBe("true");
  localStorage.clear();
});

it("stacks layers, rounds only the top one, and totals the tooltip", () => {
  render({ mode: "stacked" });
  // PRs merged is larger in every column, so it sits at the bottom.
  expect(stackOrder()).toEqual([
    ["merged", "finished"],
    ["merged", "finished"],
    ["merged", "finished"],
  ]);
  const bottom = host.querySelectorAll('[data-series="merged"]');
  const top = host.querySelectorAll('[data-series="finished"]');
  expect(bottom).toHaveLength(3);
  expect(top).toHaveLength(3);
  expect(bottom[0]?.getAttribute("d")).not.toContain("Q");
  expect(top[0]?.getAttribute("d")).toContain("Q");

  act(() => {
    plot().focus();
  });
  expect(tooltip()).toContain("Streams finished3");
  expect(tooltip()).toContain("PRs merged6");
  expect(tooltip()).toContain("Total9");
});

it("rounds the lower layer when nothing is stacked on it", () => {
  render({
    mode: "stacked",
    series: [
      { key: "input", name: "Input", color: "var(--series-1)", values: [5, 5, 5] },
      { key: "output", name: "Output", color: "var(--series-2)", values: [1, 0, 1] },
    ],
  });
  const bottom = host.querySelectorAll('[data-series="input"]');
  expect(bottom[0]?.getAttribute("d")).not.toContain("Q");
  expect(bottom[1]?.getAttribute("d")).toContain("Q");
});

it("orders each column's stack by its own values, smallest on top", () => {
  render({
    mode: "stacked",
    series: [
      { key: "a", name: "A", color: "var(--series-1)", values: [5, 1, 3] },
      { key: "b", name: "B", color: "var(--series-2)", values: [1, 5, 3] },
      { key: "c", name: "C", color: "var(--series-3)", values: [3, 3, 3] },
    ],
  });
  // Ties keep the series order.
  expect(stackOrder()).toEqual([
    ["a", "c", "b"],
    ["b", "c", "a"],
    ["a", "b", "c"],
  ]);
  // A is at the bottom of the first column and on top of the second, so only
  // the second gets rounded corners.
  const a = host.querySelectorAll('[data-series="a"]');
  expect(a[0]?.getAttribute("d")).not.toContain("Q");
  expect(a[1]?.getAttribute("d")).toContain("Q");
});

it("moves a stacked series hovered in the legend to the baseline", () => {
  render({
    mode: "stacked",
    series: [
      { key: "a", name: "A", color: "var(--series-1)", values: [5, 1, 3] },
      { key: "b", name: "B", color: "var(--series-2)", values: [1, 5, 3] },
      { key: "c", name: "C", color: "var(--series-3)", values: [3, 3, 3] },
    ],
  });
  const row = [...host.querySelectorAll(".metrics-chart-legend li")].find(
    (item) => item.textContent === "B9",
  );
  if (!row) throw new Error("No legend row for B");

  act(() => {
    row.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
  });
  // B is at the bottom of every column; the rest keep largest-first.
  expect(stackOrder()).toEqual([
    ["b", "a", "c"],
    ["b", "c", "a"],
    ["b", "a", "c"],
  ]);
  const b = host.querySelectorAll('[data-series="b"]');
  expect(b[0]?.getAttribute("d")).not.toContain("Q");
  expect(host.querySelectorAll('[data-series="a"].metrics-chart-faded')).toHaveLength(3);

  act(() => {
    row.dispatchEvent(new MouseEvent("mouseout", { bubbles: true, relatedTarget: document.body }));
  });
  expect(stackOrder()).toEqual([
    ["a", "c", "b"],
    ["b", "c", "a"],
    ["a", "b", "c"],
  ]);

  // Focusing B's checkbox does the same from the keyboard.
  act(() => {
    checkbox("B").focus();
  });
  expect(stackOrder().every((column) => column[0] === "b")).toBe(true);
  act(() => {
    checkbox("B").blur();
  });
  expect(stackOrder()[0]).toEqual(["a", "c", "b"]);
});

it("draws one series as a line with a swatch and its own total", () => {
  render({
    title: "Time with an agent running",
    mode: "line",
    series: [
      {
        key: "running",
        name: "Agent running",
        color: "var(--series-1)",
        values: [10, 50, 30],
        total: "30%",
      },
    ],
    format: (value) => `${String(value)}%`,
    yTicks: [0, 25, 50, 75, 100],
  });
  expect(host.querySelectorAll('[role="checkbox"]')).toHaveLength(0);
  expect(host.querySelector(".metrics-chart-legend .metrics-chart-legend-mark")).not.toBeNull();
  expect(legendRows()).toEqual(["Agent running30%"]);
  expect(host.querySelectorAll('[data-series="running"]')).toHaveLength(1);
  expect(host.querySelector(".metrics-chart-area")).not.toBeNull();
  const yLabels = [...host.querySelectorAll(".metrics-chart-y-label")];
  expect(yLabels.map((label) => label.textContent)).toEqual(["0%", "25%", "50%", "75%", "100%"]);

  hover(1);
  expect(tooltip()).toContain("Agent running10%");
  expect(tooltip()).not.toContain("Total");
  expect(host.querySelector(".metrics-chart-rule")).not.toBeNull();
  expect(host.querySelector(".metrics-chart-band")).toBeNull();
});

it("gives every chart in a group the widest legend's width", () => {
  // happy-dom has no layout: make a legend as wide as its text.
  const measure = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      return new DOMRect(0, 0, this.textContent.length * 10, 0);
    });
  act(() => {
    root.render(
      <ChartLegendGroup>
        <TimeSeriesChart
          title="Short"
          series={[{ key: "a", name: "A", color: "var(--series-1)", values: [1] }]}
          starts={STARTS.slice(0, 1)}
          grain="day"
          mode="line"
          format={String}
        />
        <TimeSeriesChart
          title="Long"
          series={SERIES}
          starts={STARTS}
          grain="day"
          mode="bar"
          format={String}
        />
      </ChartLegendGroup>,
    );
  });
  // "Streams finished6PRs merged15" is 29 characters. The width goes on the
  // group, so both charts (and anything else inside it) inherit it.
  const group = host.querySelector<HTMLElement>(".metrics-chart-group");
  expect(group?.style.getPropertyValue("--legend-width")).toBe("290px");
  expect(group?.querySelectorAll("figure")).toHaveLength(2);
  measure.mockRestore();
});

it("uses a series' check color on its checkbox", () => {
  render({
    series: [FINISHED, { ...MERGED, color: "var(--text)", checkColor: "var(--surface)" }],
  });
  expect(checkbox("Streams finished").style.getPropertyValue("--checkbox-check")).toBe("");
  expect(checkbox("PRs merged").style.getPropertyValue("--checkbox-check")).toBe("var(--surface)");
});

it("puts the legend beside the plot, labeled by the chart", () => {
  render();
  expect(host.querySelector(".metrics-chart-side")).not.toBeNull();
  expect(host.querySelector(".metrics-chart-head .metrics-chart-legend")).toBeNull();
  const legend = host.querySelector(".metrics-chart-body .metrics-chart-legend");
  expect(legend?.getAttribute("aria-label")).toBe("Output series");

  render({
    mode: "line",
    series: [
      { key: "running", name: "Agent running", color: "var(--series-1)", values: [1, 2, 3] },
    ],
  });
  expect(host.querySelector(".metrics-chart-head .metrics-chart-legend")).toBeNull();
  expect(host.querySelector(".metrics-chart-body .metrics-chart-legend")).not.toBeNull();

  render({
    series: [
      ...SERIES,
      { key: "opened", name: "PRs opened", color: "var(--series-3)", values: [0, 1, 0] },
    ],
  });
  expect(host.querySelector(".metrics-chart-side")).not.toBeNull();
  expect(host.querySelector(".metrics-chart-head .metrics-chart-legend")).toBeNull();
  expect(host.querySelector(".metrics-chart-body .metrics-chart-legend")).not.toBeNull();
  expect(legendRows()).toEqual(["Streams finished6", "PRs merged15", "PRs opened1"]);
  expect(host.querySelectorAll('[role="checkbox"]')).toHaveLength(3);
  // Zero values draw no bar.
  expect(host.querySelectorAll('[data-series="opened"]')).toHaveLength(1);
});
