import { describe, expect, it } from "vitest";
import "./edits.js";

const card = { sheet: "/style.css", path: [".card"], index: 0, zero: [] };
const other = { ...card, path: [".other"] };
const write = (name, value, home = card) => ({ name, value, home });
/** What gets through of `writes` when they answer `message`. */
const through = (message, writes) => {
  const edits = globalThis.createEdits();
  return edits.answer(edits.ask(message), writes);
};

describe("what a page may write for a person's edit", () => {
  const style = { type: "style", changes: { color: "green" } };

  it("takes the value that was asked for, once", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask(style);
    expect(edits.answer(edit, [write("color", "green")])).toEqual([write("color", "green")]);
    // Not waiting, so no answer at all: nothing written, and nothing refused.
    expect(edits.answer(edit, [write("color", "green")])).toBeNull();
    expect(edits.answer(edit + 1, [write("color", "green")])).toBeNull();
    expect(edits.answer(undefined, [write("color", "green")])).toBeNull();
  });

  it("refuses another value or property, and keeps the rest", () => {
    const asked = [write("color", "green"), write("color", null)];
    expect(through(style, [write("color", "hotpink"), write("outline-color", "green"), ...asked])).toEqual(asked);
    expect(through(style, [write("constructor", undefined), write("outline-color", null)])).toEqual([]);
  });

  it("refuses to answer an edit from before one that's been answered", () => {
    const edits = globalThis.createEdits();
    const [first, second] = [edits.ask(style), edits.ask({ type: "style", changes: { color: "blue" } })];
    expect(edits.answer(second, [write("color", "blue")])).toHaveLength(1);
    expect(edits.answer(first, [write("color", "green")])).toBeNull();
  });

  it("answers nothing for an edit made before it was cleared, so nothing counts as refused", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask(style);
    edits.clear();
    expect(edits.answer(edit, [write("color", "green")])).toBeNull();
    expect(edits.step(edit, [{ name: "color", before: null, after: "green", home: card }], () => undefined)).toEqual([]);
  });

  it("lets a box grow with a layout change only", () => {
    const grown = [write("height", "auto"), write("width", "fit-content"), write("height", null)];
    expect(through({ type: "style", changes: { "padding-top": "9px" } }, grown)).toEqual(grown);
    expect(through({ type: "style", changes: { gap: "9px" } }, [write("height", "0px")])).toEqual([]);
    expect(through(style, grown)).toEqual([]);
  });

  it("only lets sides of the same kind be left at 0", () => {
    const margin = { type: "style", changes: { "margin-top": "4px" } };
    const fine = write("margin-top", "4px", { ...card, zero: ["margin-left"] });
    expect(through(margin, [fine])).toEqual([fine]);
    expect(through(margin, [write("margin-top", "4px", { ...card, zero: ["padding-left"] })])).toEqual([]);
    const border = { type: "style", changes: { "border-top-width": "4px" } };
    expect(through(border, [write("border-top-width", "4px", { ...card, zero: ["border-image"] })])).toHaveLength(1);
  });

  it("recolors with the picked color only", () => {
    const recolor = { type: "recolor", from: "red", to: "teal" };
    const fine = [write("color", "teal"), write("border-left-color", "teal", other)];
    expect(through(recolor, [...fine, write("color", "hotpink"), write("width", "teal")])).toEqual(fine);
  });

  it("only takes values out when putting an element back", () => {
    expect(through({ type: "undo" }, [write("color", null), write("color", "red")])).toEqual([write("color", null)]);
  });

  it("replays a value where it was, not elsewhere", () => {
    const replay = { type: "replay", changes: [{ name: "color", value: "red", home: card }] };
    expect(through(replay, [write("color", "red", other), write("color", "red")])).toEqual([write("color", "red")]);
    expect(through({ type: "replay", changes: [{ name: "color", value: "red", home: null }] }, [write("color", "red")])).toEqual([]);
  });

  it("undoes the edit to one rule, not to another one with the same property", () => {
    const undo = { type: "replay", changes: [{ name: "color", value: null, home: card }] };
    expect(through(undo, [write("color", null, other), write("color", null)])).toEqual([write("color", null)]);
    // Nor when what's undone wasn't in a rule, or goes back to a value.
    expect(through({ type: "replay", changes: [{ name: "color", value: null, home: null }] }, [write("color", null)])).toEqual([]);
    expect(through({ type: "replay", changes: [{ name: "color", value: "red", home: card }] }, [write("color", null, other)])).toEqual([]);
  });

  it("passes on why something isn't written", () => {
    const why = write("#text", "hi", { why: "only styles are written to code" });
    expect(through(style, [why])).toEqual([why]);
  });
});

describe("what can be undone", () => {
  it("keeps what was really there before, and drops what wasn't asked for", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask({ type: "style", changes: { color: "green" } });
    const step = (more) => ({ id: 1, name: "color", before: "hotpink", after: "green", home: card, ...more });
    const steps = [step(), step({ after: "hotpink" }), step({ name: "width" })];
    expect(edits.step(edit, steps, () => "red")).toEqual([step({ before: "red" })]);
    // One step for each edit.
    expect(edits.step(edit, steps, () => "red")).toEqual([]);
    expect(edits.answer(edit, [write("color", "green")])).toHaveLength(1);
  });

  it("goes by the page where nothing is written", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask({ type: "style", changes: { color: "green" } });
    const step = { id: 1, name: "color", before: "red", after: "green", home: card };
    expect(edits.step(edit, [step], () => undefined)).toEqual([step]);
  });
});

describe("what a sketch's board may change for a person's edit", () => {
  // The board's helper shares its page with the page's scripts: a step is checked
  // against what was asked, and against the layers selected when it was asked.
  const style = { type: "style", changes: { opacity: "0.5" } };
  const step = (node, name, after) => ({ node, name, after });

  it("keeps the asked change on a selected layer, once", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask(style, { nodes: ["n1", "n2"] });
    expect(edits.step(edit, [step("n1", "opacity", "0.5"), step("n2", "opacity", "0.5")], () => undefined)).toHaveLength(2);
    expect(edits.step(edit, [step("n1", "opacity", "0.5")], () => undefined)).toEqual([]);
  });

  it("drops a change to another layer, another property or another value", () => {
    const edits = globalThis.createEdits();
    const edit = edits.ask(style, { nodes: ["n1"] });
    expect(
      edits.step(edit, [step("n1", "opacity", "0.5"), step("n9", "opacity", "0.5"), step("n1", "#text", "pwned"), step("n1", "opacity", "0")], () => undefined),
    ).toEqual([step("n1", "opacity", "0.5")]);
    // Nothing was asked: nothing goes through.
    expect(edits.step(undefined, [step("n1", "opacity", "0.5")], () => undefined)).toEqual([]);
  });
});

describe("one inspector change on several layers of a sketch's board", () => {
  it("lets through the change to every selected layer, not only the first", () => {
    const edits = globalThis.createEdits();
    const corners = ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];
    const changes = Object.fromEntries(corners.map((name) => [name, "12px"]));
    const edit = edits.ask({ type: "style", id: 4, changes }, { nodes: ["n1", "n2", "n3"] });
    const stepped = ["n1", "n2", "n3"].flatMap((node) => corners.map((name) => ({ node, name, before: null, after: "12px", home: null })));
    expect(edits.step(edit, stepped, () => undefined)).toHaveLength(12);
  });
});
