import { describe, expect, it } from "vitest";
import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";
import { diffChunks, type DiffItem } from "./diffRows";
import { handEdited, planTyping, typedAt, untouched, type TypingPlan } from "./typedDiff";

/** A stylesheet's diff: " " unchanged, "-" taken out, "+" added. */
const items = (diff: string[], allOpen = true): DiffItem[] => {
  let oldLine = 0;
  let newLine = 0;
  const lines = diff.map((text): CodeLine => {
    const mark = text[0];
    if (mark !== "+") oldLine += 1;
    if (mark !== "-") newLine += 1;
    return {
      kind: mark === "+" ? "addition" : mark === "-" ? "deletion" : "context",
      oldLine: mark === "+" ? null : oldLine,
      newLine: mark === "-" ? null : newLine,
      text: text.slice(1),
    };
  });
  return diffChunks({ isNew: false, hunks: [{ header: "@@", lines }] }, new Set(), allOpen).flat();
};

const plan = (before: string[], after: string[]): TypingPlan => {
  const made = planTyping(items(before), items(after));
  if (made === null) throw new Error("Expected something to type");
  return made;
};

/** The rows at a moment, marked the way a diff is. */
const at = (made: TypingPlan, elapsed: number) =>
  typedAt(made, elapsed).rows.flatMap(({ item }) =>
    item.kind === "line"
      ? [
          { context: " ", addition: "+", deletion: "-", no_newline: "\\" }[item.line.kind] +
            item.line.text,
        ]
      : [],
  );

/** Every different text the one added line goes through. */
const typed = (made: TypingPlan) => {
  const seen: string[] = [];
  for (let now = 0; now <= made.duration; now += 1) {
    const text = at(made, now)
      .find((line) => line.startsWith("+"))
      ?.slice(1);
    if (text !== undefined && text !== seen.at(-1)) seen.push(text);
  }
  return seen;
};

const open = [" a {"];
const close = [" }"];

describe("typing an edit into the diff", () => {
  it("deletes the old value and types the new one, leaving the rest of the line", () => {
    const made = plan(
      [...open, "-  gap: 4px;", "+  gap: 12px;", ...close],
      [...open, "-  gap: 4px;", "+  gap: 16px;", ...close],
    );
    expect(typed(made)).toEqual(["  gap: 12px;", "  gap: 1px;", "  gap: 16px;"]);
  });

  it("puts the caret where it types, and takes it away at the end", () => {
    const made = plan([...open, "+  gap: 2px;", ...close], [...open, "+  gap: 3px;", ...close]);
    const carets = new Set<number | null>();
    for (let now = 0; now < made.duration; now += 1)
      for (const row of typedAt(made, now).rows) carets.add(row.caret);
    expect(carets).toEqual(new Set([null, 7, 8]));
    expect(typedAt(made, made.duration)).toMatchObject({ done: true });
    expect(typedAt(made, made.duration).rows.every((row) => row.caret === null)).toBe(true);
  });

  it("starts a changed line from the code it replaces", () => {
    const made = plan(
      [...open, "   gap: 4px;", ...close],
      [...open, "-  gap: 4px;", "+  gap: 8px;", ...close],
    );
    expect(at(made, 0)).toEqual([" a {", "-  gap: 4px;", "+  gap: 4px;", " }"]);
    expect(
      typedAt(made, 0).rows.flatMap((row) => (row.item.kind === "line" ? [row.motion] : [])),
    ).toEqual([null, "turn", "in", null]);
    expect(typed(made).at(-1)).toBe("  gap: 8px;");
  });

  it("types a line that replaces nothing from its start", () => {
    const made = plan([...open, ...close], [...open, "+  gap: 8px;", ...close]);
    expect(typed(made).slice(0, 3)).toEqual(["", " ", "  "]);
  });

  it("puts the old code back, then closes the line", () => {
    const made = plan(
      [...open, "-  gap: 4px;", "+  gap: 8px;", ...close],
      [...open, "   gap: 4px;", ...close],
    );
    expect(typed(made)).toEqual(["  gap: 8px;", "  gap: px;", "  gap: 4px;"]);
    const last = typedAt(made, made.duration - 1);
    expect(last.rows.map((row) => row.motion)).toContain("out");
    expect(at(made, made.duration)).toEqual([" a {", "   gap: 4px;", " }"]);
  });

  it("deletes a line whose value is taken out", () => {
    const made = plan([...open, "+  gap: 8px;", ...close], [...open, ...close]);
    expect(typed(made).at(-1)).toBe("");
    expect(at(made, made.duration)).toEqual([" a {", " }"]);
  });

  it("keeps the other changed lines still", () => {
    const made = plan(
      [...open, "+  color: red;", "+  gap: 8px;", ...close],
      [...open, "+  gap: 8px;", ...close],
    );
    expect(at(made, 0)).toEqual([" a {", "+  color: red;", "+  gap: 8px;", " }"]);
    for (let now = 0; now <= made.duration; now += 10)
      expect(at(made, now)).toContain("+  gap: 8px;");
  });

  it("goes on from what's on screen when another edit lands", () => {
    const one = plan([...open, "+  gap: 2px;", ...close], [...open, "+  gap: 345px;", ...close]);
    let now = 0;
    while (!at(one, now).includes("+  gap: 34px;")) now += 1;
    const next = planTyping(typedAt(one, now).rows, items([...open, "+  gap: 9px;", ...close]));
    if (next === null) throw new Error("Expected more to type");
    expect(typed(next)[0]).toBe("  gap: 34px;");
    expect(typed(next).at(-1)).toBe("  gap: 9px;");
  });

  it("slides unchanged lines in around a change far from the others", () => {
    const rest = Array.from({ length: 20 }, (_, n) => `   line-${String(n)}: 0;`);
    const before = ["+  gap: 2px;", ...rest];
    const after = [
      "+  gap: 2px;",
      ...rest.slice(0, 10),
      "-  line-10: 0;",
      "+  line-10: 5;",
      ...rest.slice(11),
    ];
    const there = planTyping(items(before, false), items(after, false));
    const back = planTyping(items(after, false), items(before, false));
    if (there === null || back === null) throw new Error("Expected something to type");
    expect(at(there, 0)).toContain("+  line-10: 0;");
    expect(typedAt(there, 0).rows[0]).toMatchObject({ motion: null });
    expect(at(back, back.typedBy)).toContain("+  line-10: 0;");
    expect(typedAt(back, back.duration).rows.map((row) => row.item)).toEqual(items(before, false));
  });

  it("has nothing to do when nothing changed", () => {
    const same = [...open, "+  gap: 2px;", ...close];
    expect(planTyping(items(same), items(same))).toBeNull();
  });

  it("knows a file's rows without its changes", () => {
    const rows = untouched(items([...open, "-  gap: 4px;", "+  gap: 8px;", ...close]));
    expect(
      rows.flatMap((row) => (row.kind === "line" ? [[row.line.kind, row.line.text]] : [])),
    ).toEqual([
      ["context", "a {"],
      ["context", "  gap: 4px;"],
      ["context", "}"],
    ]);
  });
});

const file = (path: string): CodeFile => ({
  path,
  oldPath: null,
  isNew: false,
  staging: null,
  binary: false,
  conflicted: false,
  additions: 1,
  deletions: 0,
  hunks: [],
  comments: [],
});

describe("the files an edit touches", () => {
  const start = {
    files: [],
    typed: new Map<string, number>(),
    entering: new Set<string>(),
    leaving: [],
  };

  it("brings in the first edited file and lets the last one out", () => {
    const a = file("a.css");
    const came = handEdited(start, [a], true);
    expect(came.entering).toEqual(new Set(["a.css"]));
    const went = handEdited({ ...came, entering: new Set() }, [], true);
    expect(went.leaving).toEqual([{ file: a, at: 0 }]);
    const back = handEdited(went, [file("a.css")], true);
    expect(back.leaving).toEqual([]);
    expect(back.entering).toEqual(new Set());
    expect(back.typed.get("a.css")).toBe(1);
  });

  it("types only into files that changed", () => {
    const [a, b] = [file("a.css"), file("b.css")];
    const next = handEdited({ ...start, files: [a, b] }, [a, file("b.css")], true);
    expect([...next.typed]).toEqual([["b.css", 1]]);
  });

  it("shows any other change at once", () => {
    const next = handEdited({ ...start, files: [file("a.css")] }, [file("b.css")], false);
    expect(next).toMatchObject({ entering: new Set(), leaving: [], typed: new Map() });
  });
});
