import { describe, expect, it } from "vitest";
import type { CodeLine } from "../bindings/CodeLine";
import { diffChunks, diffRows, fileContents } from "./diffRows";

const context = (n: number): CodeLine => ({
  kind: "context",
  oldLine: n,
  newLine: n,
  text: `line ${String(n)}`,
});

describe("diffRows", () => {
  it("keeps three lines around edits and preserves hidden lines for expansion", () => {
    const lines = Array.from({ length: 20 }, (_, i) => context(i + 1));
    lines.splice(10, 0, { kind: "addition", oldLine: null, newLine: 11, text: "added" });
    const rows = diffRows(lines);
    expect(rows.filter((row) => row.kind === "line").map((row) => row.index)).toEqual([
      7, 8, 9, 10, 11, 12, 13,
    ]);
    expect(rows.filter((row) => row.kind === "gap").map((row) => row.lines.length)).toEqual([7, 7]);
    expect(rows.flatMap((row) => (row.kind === "gap" ? row.lines : [row.line]))).toEqual(lines);
  });
});

it("bounds rendering chunks even when one long unchanged section is expanded", () => {
  const lines = Array.from({ length: 17_000 }, (_, i) => context(i + 1));
  lines.push({ kind: "addition", oldLine: null, newLine: 17_001, text: "added" });
  const file = { isNew: false, hunks: [{ header: "@@ -1,17000 +1,17001 @@", lines }] };
  const folded = diffChunks(file, new Set(), false);
  const gap = folded.flat().find((item) => item.kind === "gap");
  expect(gap?.kind).toBe("gap");
  if (gap === undefined) throw new Error("expected folded context");
  for (const chunks of [
    diffChunks(file, new Set([gap.key]), false),
    diffChunks(file, new Set(), true),
  ]) {
    expect(chunks.every((chunk) => chunk.length <= 80)).toBe(true);
    expect(chunks.flat().flatMap((item) => (item.kind === "line" ? [item.line] : []))).toEqual(
      lines,
    );
  }
});

it("keeps anchored context visible without unbounding long unchanged runs", () => {
  const lines = Array.from({ length: 17_000 }, (_, i) => context(i + 1));
  const file = { isNew: false, hunks: [{ header: "@@ -1,17000 +1,17000 @@", lines }] };
  const chunks = diffChunks(file, new Set(), false, new Set(["new:9000", "old:12000"]));
  expect(chunks.every((chunk) => chunk.length <= 80)).toBe(true);
  const visible = chunks
    .flat()
    .flatMap((item) => (item.kind === "line" ? [item.line.newLine] : []));
  expect(visible).toContain(9000);
  expect(visible).toContain(12000);
  expect(visible.length).toBeLessThan(20);
});

describe("fileContents", () => {
  const line = (kind: CodeLine["kind"], text: string): CodeLine => ({
    kind,
    oldLine: kind === "addition" || kind === "no_newline" ? null : 1,
    newLine: kind === "deletion" || kind === "no_newline" ? null : 1,
    text,
  });
  const noNewline = line("no_newline", " No newline at end of file");
  const file = (...hunks: CodeLine[][]) => ({
    hunks: hunks.map((lines) => ({ header: "@@ -1 +1 @@", lines })),
  });

  it("keeps the final newline when only the old side lacked one", () => {
    expect(fileContents(file([line("deletion", "x"), noNewline, line("addition", "x")]))).toBe(
      "x\n",
    );
  });
});
