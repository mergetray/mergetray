import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";

type DiffRow =
  | { kind: "line"; index: number; line: CodeLine }
  | { kind: "gap"; index: number; lines: CodeLine[] };

/** Three context lines per change, with the exact omitted lines kept for expansion. */
export function diffRows(
  lines: readonly CodeLine[],
  anchors: ReadonlySet<string> = new Set(),
): DiffRow[] {
  const visible = new Set<number>();
  lines.forEach((line, index) => {
    if (
      line.kind === "context" &&
      !anchors.has(`new:${String(line.newLine)}`) &&
      !anchors.has(`old:${String(line.oldLine)}`)
    )
      return;
    for (let i = Math.max(0, index - 3); i <= Math.min(lines.length - 1, index + 3); i++) {
      visible.add(i);
    }
  });
  const rows: DiffRow[] = [];
  lines.forEach((line, index) => {
    if (visible.has(index)) rows.push({ kind: "line", index, line });
    else {
      const previous = rows.at(-1);
      if (previous?.kind === "gap") previous.lines.push(line);
      else rows.push({ kind: "gap", index, lines: [line] });
    }
  });
  return rows;
}

/** A row of a file's diff: a hunk's `@@` band, a line, or a run of unchanged lines. */
export type DiffItem =
  | { kind: "header"; key: string; label: string }
  | { kind: "line"; key: string; line: CodeLine }
  | { kind: "gap"; key: string; label: string; lines: CodeLine[] };

/** Expand context before partitioning, so every rendered chunk stays bounded. */
export function diffChunks(
  file: Pick<CodeFile, "isNew" | "hunks">,
  expanded: ReadonlySet<string>,
  allOpen: boolean,
  anchors: ReadonlySet<string> = new Set(),
): DiffItem[][] {
  const items: DiffItem[] = [];
  file.hunks.forEach((hunk, h) => {
    const rows = diffRows(hunk.lines, anchors);
    if (!file.isNew && rows[0]?.kind !== "gap")
      items.push({ kind: "header", key: `${String(h)}:h`, label: hunk.header });
    rows.forEach((row, index) => {
      const key = `${String(h)}:${String(row.index)}`;
      if (row.kind === "gap" && (allOpen || expanded.has(key))) {
        row.lines.forEach((line, i) => {
          items.push({ kind: "line", key: `${key}:${String(i)}`, line });
        });
      } else {
        items.push(
          row.kind === "gap"
            ? {
                kind: "gap",
                key,
                label: index === 0 && !file.isNew ? hunk.header : "",
                lines: row.lines,
              }
            : { kind: "line", key, line: row.line },
        );
      }
    });
  });
  return Array.from({ length: Math.ceil(items.length / 80) }, (_, i) =>
    items.slice(i * 80, (i + 1) * 80),
  );
}

/** A folded row of a file, at its first line's place among all the file's diff lines. */
interface FoldedRow {
  kind: "header" | "line" | "gap";
  at: number;
  label: string;
}

/**
 * A file's rows folded the way `diffChunks` draws them with nothing opened,
 * each placed among all its hunks' lines: what a file typing out shows, so it
 * keeps the shape it ends with.
 */
export function foldedRows(file: Pick<CodeFile, "isNew" | "hunks">): FoldedRow[] {
  const rows: FoldedRow[] = [];
  let offset = 0;
  for (const hunk of file.hunks) {
    const folded = diffRows(hunk.lines);
    if (!file.isNew && folded[0]?.kind !== "gap")
      rows.push({ kind: "header", at: offset, label: hunk.header });
    folded.forEach((row, index) => {
      rows.push({
        kind: row.kind,
        at: offset + row.index,
        label: row.kind === "gap" && index === 0 && !file.isNew ? hunk.header : "",
      });
    });
    offset += hunk.lines.length;
  }
  return rows;
}

/** Whether a file has a new side to copy: a deleted file or one without lines has none. */
export function hasContents(file: Pick<CodeFile, "hunks">): boolean {
  return file.hunks.some((hunk) =>
    hunk.lines.some((line) => line.kind === "context" || line.kind === "addition"),
  );
}

/**
 * The file as it is now, from a full-context diff: every line but the removed
 * ones. Lines come without carriage returns, so CRLF files copy with LF endings.
 */
export function fileContents(file: Pick<CodeFile, "hunks">): string {
  let text = "";
  let last: CodeLine["kind"] | null = null;
  for (const line of file.hunks.flatMap((hunk) => hunk.lines)) {
    if (line.kind === "no_newline") {
      // The marker follows the line it describes; keep the new side's ending.
      if (last !== "deletion" && text.endsWith("\n")) text = text.slice(0, -1);
      continue;
    }
    last = line.kind;
    if (line.kind !== "deletion") text += `${line.text}\n`;
  }
  return text;
}
