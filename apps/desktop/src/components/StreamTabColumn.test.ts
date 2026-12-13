// The Pull Request tab keeps to the same centered 768px column as the Context tab.
// It has regressed to filling the whole panel more than once. happy-dom does no layout,
// so this checks the shared rule and that both tabs are wired to it.
import { describe, expect, it } from "vitest";

import styles from "../styles.css?raw";
import streamView from "./StreamView.tsx?raw";

const COLUMN = "stream-tab-column";

/** The declarations of every rule whose selector list is exactly `selector`. */
function rulesFor(selector: string): string[] {
  const bodies: string[] = [];
  const normalized = (text: string) => text.replace(/\s+/g, " ").trim();
  for (const match of styles.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const [, selectors = "", body = ""] = match;
    const cleaned = normalized(selectors.replace(/\/\*[\s\S]*?\*\//g, ""));
    if (cleaned === selector) bodies.push(body);
  }
  return bodies;
}

/** The JSX a tab renders, from its marker to the next tab or the end of the function. */
function tabSource(marker: string, end: RegExp): string {
  const start = streamView.indexOf(marker);
  expect(start, `${marker} not found in StreamView.tsx`).toBeGreaterThanOrEqual(0);
  const rest = streamView.slice(start + marker.length);
  const stop = rest.search(end);
  expect(stop, `${String(end)} not found after ${marker}`).toBeGreaterThanOrEqual(0);
  return marker + rest.slice(0, stop);
}

/** The first className in some JSX. */
function firstClassName(source: string): string {
  const match = /className="([^"]*)"/.exec(source);
  return match?.[1] ?? "";
}

describe("stream tab reading column", () => {
  it("centers the shared column at 768px", () => {
    const rules = rulesFor(`.stream-tab-scroll > .${COLUMN}`);
    expect(rules).toHaveLength(1);
    const body = rules[0] ?? "";
    expect(body).toMatch(/--ctx-margin:\s*max\([^;]*100cqi - 768px\) \/ 2\)\)/);
    expect(body).toMatch(/margin-inline:\s*var\(--ctx-margin\)/);
  });

  it("holds the Context tab to the column", () => {
    const tab = tabSource("function ContextTab(", /\n\s*function /);
    expect(firstClassName(tab).split(" ")).toContain(COLUMN);
  });

  it("holds the Pull Request tab to the same column", () => {
    const tab = tabSource('"pull-request": (', /\n\s*activity:/);
    expect(firstClassName(tab).split(" ")).toContain(COLUMN);
  });
});
