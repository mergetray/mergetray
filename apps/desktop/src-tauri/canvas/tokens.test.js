import { describe, expect, it } from "vitest";
import "./tokens.js";

// The shape the core reports (design_tokens in the core), cut down to a few values.
const usage = (id, category, value, count, status, extra = {}) => ({
  id,
  category,
  kind: null,
  value,
  raw: value,
  amount: null,
  unit: "",
  oklch: null,
  mirrored: null,
  roles: [],
  count,
  places: [{ file: "src/app/page.tsx", line: count }],
  status,
  dark: false,
  ...extra,
});
const HARD = { kind: "hard_coded" };
const report = () => ({
  sources: [{ kind: "tailwind_theme", file: "src/app/globals.css" }],
  tokens: [
    {
      name: "--color-background",
      category: "colour",
      kind: null,
      light: "oklch(1 0 0)",
      dark: "oklch(0.145 0 0)",
      file: "src/app/globals.css",
      line: 5,
      source: "tailwind_theme",
      count: 6,
    },
    {
      name: "--radius-lg",
      category: "radius",
      kind: null,
      light: "0.625rem",
      dark: null,
      file: "src/app/globals.css",
      line: 8,
      source: "tailwind_theme",
      count: 2,
    },
  ],
  usages: [
    usage("token:--color-background", "colour", "--color-background", 6, { kind: "tokenised", token: "--color-background" }),
    usage("token:slate-500", "colour", "slate-500", 2, { kind: "tokenised", token: "slate-500" }),
    usage("colour:#333333", "colour", "#333333", 3, HARD, { mirrored: "oklch(0.679 0 0)" }),
    usage("colour:#343434", "colour", "#343434", 1, { kind: "near_duplicate", of: "colour:#333333" }, { mirrored: "oklch(0.675 0 0)" }),
    usage("colour:#2563eb", "colour", "#2563eb", 4, HARD, { mirrored: "oklch(0.454 0.2 262)" }),
    usage("token:--radius-lg", "radius", "--radius-lg", 2, { kind: "tokenised", token: "--radius-lg" }),
  ],
  modes: "both",
  unread: [],
  tailwind: true,
  truncated: false,
  analysis: {
    categories: [
      { category: "colour", status: "needs_work", tokens: 1, values: 3, uses: 16, tokenised: 8, groups: [{ keeper: "colour:#333333", members: ["colour:#343434"] }], base: null, offScale: [], scale: null },
      { category: "typography", status: "none", tokens: 0, values: 0, uses: 0, tokenised: 0, groups: [], base: null, offScale: [], scale: null },
      { category: "spacing", status: "none", tokens: 0, values: 0, uses: 0, tokenised: 0, groups: [], base: null, offScale: [], scale: null },
      { category: "radius", status: "good", tokens: 1, values: 0, uses: 2, tokenised: 2, groups: [], base: null, offScale: [], scale: null },
      { category: "shadow", status: "none", tokens: 0, values: 0, uses: 0, tokenised: 0, groups: [], base: null, offScale: [], scale: null },
    ],
    proposal: [
      { id: "colour:#333333", name: "foreground", category: "colour", kind: null, light: "#333333", dark: "oklch(0.679 0 0)", folds: ["colour:#333333", "colour:#343434"], existing: null },
      { id: "colour:#2563eb", name: "primary", category: "colour", kind: null, light: "#2563eb", dark: "oklch(0.454 0.2 262)", folds: ["colour:#2563eb"], existing: null },
    ],
    singleMode: false,
    reserved: [
      { category: "colour", kind: null, name: "background" },
      { category: "colour", kind: null, name: "slate-500" },
      { category: "colour", kind: null, name: "foreground-2" },
    ],
  },
});
const NO_EDITS = { names: {}, unmerged: [], dropped: [] };

describe("the Tokens group in the Design system list", () => {
  it("lists every category with its count and how much of it is tokenised", () => {
    expect(globalThis.tokenRows(report())).toEqual([
      { category: "colour", label: "Colours", count: 5, adoption: "50% tokenised", status: "needs_work" },
      { category: "typography", label: "Typography", count: 0, adoption: "", status: "none" },
      { category: "spacing", label: "Spacing", count: 0, adoption: "", status: "none" },
      { category: "radius", label: "Radius", count: 1, adoption: "100% tokenised", status: "good" },
      { category: "shadow", label: "Shadows", count: 0, adoption: "", status: "none" },
    ]);
  });

  it("has nothing to list without a report", () => {
    expect(globalThis.tokenRows(null)).toEqual([]);
  });
});

describe("a token page", () => {
  it("shows tokens with light and dark side by side, then the values that bypass them", () => {
    const view = globalThis.tokenPageView(report(), "colour", NO_EDITS);
    expect(view.title).toBe("Colours");
    expect(view.status).toBe("Needs work");
    expect(view.line).toBe("2 tokens and 3 hard-coded values. 50% of 16 uses are tokenised.");
    expect(view.values.map((row) => [row.label, row.status, row.count])).toEqual([
      ["--color-background", "Token", 6],
      ["slate-500", "Token", 2],
      ["#2563eb", "Hard-coded", 4],
      ["#333333", "Hard-coded", 3],
      ["#343434", "Near-duplicate", 1],
    ]);
    const background = view.values[0];
    expect(background.light).toBe("oklch(1 0 0)");
    expect(background.dark).toBe("oklch(0.145 0 0)");
    expect(background.file).toBe("src/app/globals.css");
    expect(view.values[4].of).toBe("#333333");
    expect(view.values[2].places).toEqual([{ file: "src/app/page.tsx", line: 4 }]);
  });

  it("has a before and after where the category needs work", () => {
    const view = globalThis.tokenPageView(report(), "colour", NO_EDITS);
    expect(view.compare.now.map((group) => [group.keeper.label, group.members.map((row) => row.label)])).toEqual([
      ["#2563eb", []],
      ["#333333", ["#343434"]],
    ]);
    expect(view.compare.system.map((token) => [token.name, token.light, token.dark, token.folds])).toEqual([
      ["foreground", "#333333", "oklch(0.679 0 0)", ["#333333", "#343434"]],
      ["primary", "#2563eb", "oklch(0.454 0.2 262)", ["#2563eb"]],
    ]);
    expect(view.compare.button).toBe("Turn this into your design system?");
    expect(view.compare.disabled).toBe(false);
    expect(view.compare.problem).toBe("");
  });

  it("has no before and after where it's good", () => {
    const view = globalThis.tokenPageView(report(), "radius", NO_EDITS);
    expect(view.status).toBe("Good");
    expect(view.compare).toBe(null);
  });

  it("says when the repo has one mode, and when the config had values it couldn't read", () => {
    const one = { ...report(), modes: "light", unread: [{ file: "tailwind.config.js", line: 9, key: "theme.extend.colors.accent" }] };
    one.analysis = { ...one.analysis, singleMode: true };
    const view = globalThis.tokenPageView(one, "colour", NO_EDITS);
    expect(view.notes).toEqual([
      "This app has light mode only. Dark values are proposed by mirroring lightness.",
      "Not read without running the config: theme.extend.colors.accent (tailwind.config.js:9).",
    ]);
  });
});

describe("editing the proposal before saying yes", () => {
  it("renames, unmerges and drops tokens", () => {
    const edits = { names: { "colour:#2563eb": "brand" }, unmerged: ["colour:#343434"], dropped: [] };
    const view = globalThis.tokenPageView(report(), "colour", edits);
    expect(view.compare.system.map((token) => [token.name, token.light, token.dark, token.folds])).toEqual([
      ["foreground", "#333333", "oklch(0.679 0 0)", ["#333333"]],
      ["brand", "#2563eb", "oklch(0.454 0.2 262)", ["#2563eb"]],
      // `foreground-2` is taken by the project already.
      ["foreground-3", "#343434", "oklch(0.675 0 0)", ["#343434"]],
    ]);
    const dropped = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, dropped: ["colour:#2563eb"] });
    expect(dropped.compare.system.map((token) => token.name)).toEqual(["foreground"]);
  });

  it("keeps a dark-only value as the dark one when it's unmerged", () => {
    const dark = report();
    dark.usages[3] = { ...dark.usages[3], dark: true };
    const view = globalThis.tokenPageView(dark, "colour", { ...NO_EDITS, unmerged: ["colour:#343434"] });
    const split = view.compare.system.find((token) => token.id === "colour:#343434");
    expect([split.light, split.dark]).toEqual(["oklch(0.675 0 0)", "#343434"]);
  });

  it("can't rename a token to one the project or Tailwind already has", () => {
    const view = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, names: { "colour:#2563eb": "background" } });
    expect(view.compare.problem).toBe("background is already a token. Pick another name.");
    expect(view.compare.disabled).toBe(true);
    // Only within its category.
    const radius = { ...report() };
    radius.analysis = { ...radius.analysis, reserved: [{ category: "radius", kind: null, name: "primary" }] };
    expect(globalThis.tokenPageView(radius, "colour", NO_EDITS).compare.problem).toBe("");
  });

  it("can't name a spacing token after a step of Tailwind's scale", () => {
    const spaced = report();
    spaced.usages.push(usage("spacing:13px", "spacing", "13px", 1, HARD));
    spaced.analysis = {
      ...spaced.analysis,
      categories: spaced.analysis.categories.map((each) => (each.category === "spacing" ? { ...each, status: "needs_work", values: 1, uses: 1 } : each)),
      proposal: [{ id: "spacing:13px", name: "gutter", category: "spacing", kind: null, light: "13px", dark: null, folds: ["spacing:13px"], existing: null }],
    };
    const named = (name, whole) =>
      globalThis.tokenPageView({ ...spaced, analysis: { ...spaced.analysis, wholeSpacingReserved: whole } }, "spacing", {
        ...NO_EDITS,
        names: { "spacing:13px": name },
      }).compare.problem;
    expect(named("13", true)).toBe("13 is already a token. Pick another name.");
    expect(named("13", false)).toBe("");
    expect(named("gutter", true)).toBe("");
  });

  it("can't say yes until every name is unique and well formed", () => {
    const twice = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, names: { "colour:#2563eb": "foreground" } });
    expect(twice.compare.problem).toBe("Two tokens are named foreground.");
    expect(twice.compare.disabled).toBe(true);
    const blank = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, names: { "colour:#2563eb": " " } });
    expect(blank.compare.problem).toBe("Every token needs a name.");
    const odd = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, names: { "colour:#2563eb": "Brand Blue" } });
    expect(odd.compare.problem).toBe("Brand Blue: use lowercase letters, digits and dashes.");
    const none = globalThis.tokenPageView(report(), "colour", { ...NO_EDITS, dropped: ["colour:#2563eb", "colour:#333333"] });
    expect(none.compare.problem).toBe("Nothing to add.");
    expect(none.compare.disabled).toBe(true);
  });

  it("sends only the new tokens, as approved", () => {
    const edits = { names: { "colour:#2563eb": "brand" }, unmerged: [], dropped: [] };
    const view = globalThis.tokenPageView(report(), "colour", edits);
    expect(globalThis.approvedTokens(view.compare.system)).toEqual([
      { name: "foreground", category: "colour", kind: null, light: "#333333", dark: "oklch(0.679 0 0)" },
      { name: "brand", category: "colour", kind: null, light: "#2563eb", dark: "oklch(0.454 0.2 262)" },
    ]);
    const folded = [{ ...view.compare.system[0], existing: "--color-foreground" }];
    expect(globalThis.approvedTokens(folded)).toEqual([]);
  });
});

describe("what the page highlights on the current screen", () => {
  it("asks the page for the elements that use a value", () => {
    expect(globalThis.highlightAsk(report().usages[2])).toEqual({ type: "highlight", category: "colour", kind: null, value: "#333333" });
    expect(globalThis.highlightAsk(report().usages[0])).toEqual(null);
  });
});
