import { describe, expect, it } from "vitest";
import "./system.js";

const offer = (sniff) => globalThis.designOffer(sniff);

describe("what the design system section offers before any agent", () => {
  const POINTS = [
    "Edit components and their variants on the canvas.",
    "Create new components and add them to your screens.",
  ];

  it("offers to build a component library from the components it found", () => {
    expect(offer({ stack: "Next.js", count: 23, names: ["Button", "Card", "Input", "Badge", "Tabs", "Logo"] })).toEqual({
      title: "We found 23 components",
      line: "Turn your existing components into a visual design system in MergeTray.",
      points: POINTS,
      button: "Build component library",
      ask: "describe",
    });
  });

  it("speaks of one component in the singular", () => {
    expect(offer({ stack: "SwiftUI", count: 1, names: ["Badge"] })).toEqual({
      title: "We found 1 component",
      line: "Turn your existing component into a visual design system in MergeTray.",
      points: POINTS,
      button: "Build component library",
      ask: "describe",
    });
  });

  it("offers to create a design system when it found no components", () => {
    expect(offer({ stack: "Next.js", count: 0, names: [] })).toEqual({
      title: "Create your design system",
      line: "An agent will write a starter set of components for this Next.js app.",
      button: "Get started",
      ask: "create",
    });
  });

  it("offers the same for a repo it can't place, or no checkout", () => {
    expect(offer({ stack: null, count: 0, names: [] }).line).toBe("An agent will write a starter set of components.");
    expect(offer(null)).toMatchObject({ title: "Create your design system", button: "Get started", ask: "create" });
  });
});

describe("the design system filling in while an agent writes it", () => {
  const landed = (name, folder = "ui") => ({ name, folder, slug: name.toLowerCase(), file: "", examples: [] });
  const live = (name, folder = "ui") => ({ name, folder, slug: name.toLowerCase(), examples: [] });
  const found = (names, folder = "ui") => names.map((name) => ({ name, folder }));
  const sniff = {
    stack: "Next.js",
    count: 5,
    names: ["Button", "Card", "Input", "Badge", "Tabs"],
    components: found(["Badge", "Button", "Card", "Input", "Tabs"]),
  };
  const view = (progress, library = [], sniffed = sniff) =>
    globalThis.designProgressView({ progress, library, sniff: sniffed });
  const working = (more) => ({ sessionId: "s1", creating: false, state: "working", line: "Reading button.tsx", error: null, landed: [], ...more });
  const shownRows = (shown) => shown.rows.map((row) => `${row.folder}/${row.name}:${row.state}`);

  it("counts what's landed against what MergeTray found", () => {
    const shown = view(working({ landed: [landed("Button"), landed("Card")] }), [live("Button")]);
    expect(shown.counter).toBe("2 of 5");
    expect(shown.done).toBe(2);
    expect(shown.total).toBe(5);
  });

  it("lists every component found, in its folder, each filling in where it stands", () => {
    const sniffed = {
      ...sniff,
      count: 7,
      components: [...found(["Accordion", "Badge", "Button", "Card"]), ...found(["Heading", "Logo", "StatusDot"], "brand")],
    };
    expect(shownRows(view(working(), [], sniffed))).toEqual([
      "ui/Accordion:placeholder",
      "ui/Badge:placeholder",
      "ui/Button:placeholder",
      "ui/Card:placeholder",
      "brand/Heading:placeholder",
      "brand/Logo:placeholder",
      "brand/StatusDot:placeholder",
    ]);
    // Button is written, Logo is live: each in its own place, the rest still to come.
    expect(shownRows(view(working({ landed: [landed("Button"), landed("Logo", "brand")] }), [live("Logo", "brand")], sniffed))).toEqual([
      "ui/Accordion:placeholder",
      "ui/Badge:placeholder",
      "ui/Button:warming",
      "ui/Card:placeholder",
      "brand/Heading:placeholder",
      "brand/Logo:live",
      "brand/StatusDot:placeholder",
    ]);
    expect(view(working(), [], sniffed)).not.toHaveProperty("more");
  });

  it("orders rows as the final list will, so nothing moves when it's done", () => {
    const library = [live("Tabs"), live("Logo", "brand"), live("Badge"), live("Heading", "brand")];
    expect(globalThis.designOrder(library).map((each) => `${each.folder}/${each.name}`)).toEqual([
      "ui/Badge",
      "ui/Tabs",
      "brand/Heading",
      "brand/Logo",
    ]);
    const done = view(working({ state: "done", landed: library.map((each) => landed(each.name, each.folder)) }), library, {
      ...sniff,
      count: 4,
      components: [],
    });
    expect(done.rows.map((row) => row.name)).toEqual(globalThis.designOrder(library).map((each) => each.name));
  });

  it("puts a component where it landed, even in a folder MergeTray didn't expect", () => {
    const shown = view(working({ landed: [landed("ThemeToggle", "theme")] }), [], {
      ...sniff,
      count: 2,
      components: [...found(["Button"]), ...found(["ThemeToggle"], "site")],
    });
    expect(shownRows(shown)).toEqual(["ui/Button:placeholder", "theme/ThemeToggle:warming"]);
  });

  it("never counts more found than landed", () => {
    const shown = view(working({ landed: ["A", "B", "C", "D", "E", "F"].map((name) => landed(name)) }));
    expect(shown.counter).toBe("6 of 6");
    expect(shown.rows.some((row) => row.state === "placeholder")).toBe(false);
  });

  it("says how many it's written for a starter set, with one place held while it works", () => {
    const shown = view(working({ creating: true, landed: [landed("Button")] }), [], { stack: "Next.js", count: 0, names: [], components: [] });
    expect(shown.counter).toBe("1 written");
    expect(shown.total).toBe(null);
    expect(shown.rows.filter((row) => row.state === "placeholder")).toEqual([{ name: "", folder: "", state: "placeholder" }]);
    expect(view(working({ creating: true })).counter).toBe("");
  });

  it("works until the session is done and every landed one is live", () => {
    expect(view(working({ landed: [landed("Button")] }), [live("Button")]).finished).toBe(false);
    expect(view(working({ state: "restarting", landed: [landed("Button")] }), [live("Button")]).finished).toBe(false);
    expect(view(working({ state: "done", landed: [landed("Button"), landed("Card")] }), [live("Button")]).finished).toBe(false);
    const done = view(working({ state: "done", landed: [landed("Button")] }), [live("Button")]);
    expect(done.finished).toBe(true);
    expect(done.working).toBe(false);
    expect(done.rows.some((row) => row.state === "placeholder")).toBe(false);
  });

  it("stops waiting for the page's server a while after the agent is done", () => {
    const progress = working({ state: "done", landed: [landed("Button"), landed("Card")] });
    const waited = (donePolls) =>
      globalThis.designProgressView({ progress, library: [live("Button")], sniff, donePolls });
    expect(waited(29).stalled).toBe(false);
    expect(shownRows(waited(29))).toEqual(["ui/Button:live", "ui/Card:warming"]);
    const stalled = waited(30);
    expect(stalled.stalled).toBe(true);
    expect(stalled.finished).toBe(false);
    expect(stalled.working).toBe(false);
    expect(shownRows(stalled)).toEqual(["ui/Button:live", "ui/Card:unserved"]);
    expect(stalled.line).toBe("Done. The page's server doesn't list every component yet.");
    // Nothing left to wait for: done as ever.
    const all = globalThis.designProgressView({ progress, library: [live("Button"), live("Card")], sniff, donePolls: 30 });
    expect(all.stalled).toBe(false);
    expect(all.finished).toBe(true);
  });

  it("waits again after Check again, and settles once the server lists the rest", () => {
    const progress = working({ state: "done", landed: [landed("Button"), landed("Card")] });
    // Check again starts the count over: warming up, not given up on.
    const again = globalThis.designProgressView({ progress, library: [live("Button")], sniff, donePolls: 0 });
    expect(again.stalled).toBe(false);
    expect(shownRows(again)).toEqual(["ui/Button:live", "ui/Card:warming"]);
    const listed = globalThis.designProgressView({ progress, library: [live("Button"), live("Card")], sniff, donePolls: 3 });
    expect(listed.finished).toBe(true);
    expect(shownRows(listed)).toEqual(["ui/Button:live", "ui/Card:live"]);
  });

  it("is working while the agent works, waits, or the server restarts", () => {
    for (const state of ["working", "waiting", "restarting"]) expect(view(working({ state })).working).toBe(true);
    expect(view(working({ state: "failed" })).working).toBe(false);
    expect(view(null).working).toBe(true); // started, not heard from yet
  });

  it("says what went wrong when it fails, keeping what landed", () => {
    const shown = view(working({ state: "failed", error: "model exploded", landed: [landed("Button")] }));
    expect(shown.error).toBe("model exploded");
    expect(shown.rows.map((row) => row.state)).toEqual(["warming"]);
  });

  it("lights a tile for each quarter done, or each one written for a starter set", () => {
    expect(view(working({ landed: [] })).lit).toBe(0);
    expect(view(working({ landed: [landed("A")] }), [], { ...sniff, count: 4 }).lit).toBe(1);
    expect(view(working({ landed: ["A", "B", "C"].map((name) => landed(name)) }), [], { ...sniff, count: 12 }).lit).toBe(1);
    expect(view(working({ state: "done", landed: [landed("A")] }), [live("A")], { ...sniff, count: 1 }).lit).toBe(4);
    expect(view(working({ creating: true, landed: ["A", "B", "C", "D", "E"].map((name) => landed(name)) })).lit).toBe(4);
  });

  it("names the work and the line, with a line before the agent has said anything", () => {
    expect(view(working({})).title).toBe("Building component library");
    expect(view(working({ creating: true })).title).toBe("Creating your design system");
    expect(view(working({ line: null })).line).toBe("Starting the agent");
    expect(view(null).line).toBe("Starting the agent");
  });
});

describe("a component's props on the canvas", () => {
  const variant = { type: "select", options: ["default", "outline", "secondary", "ghost", "destructive", "link", "signal"], default: "default" };
  const orientation = { type: "select", options: ["horizontal", "vertical"], default: "horizontal" };
  const size = { type: "select", options: ["sm", "md", "lg"], default: "md" };
  const disabled = { type: "boolean", default: false };
  const label = { type: "text", default: "Book contact" };

  it("picks a segmented control for a few short options, a menu for more", () => {
    expect(globalThis.propControl(size)).toBe("segmented");
    expect(globalThis.propControl(orientation)).toBe("segmented");
    expect(globalThis.propControl(variant)).toBe("menu");
    expect(globalThis.propControl(disabled)).toBe("switch");
    expect(globalThis.propControl(label)).toBe("text");
    expect(globalThis.propControl({ type: "mystery" })).toBe("text");
  });

  it("sums each up in a line for its definition", () => {
    expect(globalThis.propSummary(size)).toBe("sm, md, lg");
    expect(globalThis.propSummary(disabled)).toBe("on, off");
    expect(globalThis.propSummary(label)).toBe("text");
  });

  const props = { variant, size, disabled, label };

  // What the example page shows: only what differs from each default, and
  // only values the prop has, as JSON in the address.
  it("asks for the props chosen that differ from their defaults", () => {
    expect(globalThis.propsQuery(props, {})).toBe("");
    expect(globalThis.propsQuery(props, { variant: "default", disabled: false })).toBe("");
    const query = globalThis.propsQuery(props, { size: "lg", variant: "signal", disabled: true, label: "Abort uplink" });
    expect(query.startsWith("props=")).toBe(true);
    expect(JSON.parse(decodeURIComponent(query.slice(6)))).toEqual({ variant: "signal", size: "lg", disabled: true, label: "Abort uplink" });
  });

  it("leaves out values a prop doesn't have, and props the component doesn't", () => {
    expect(globalThis.propsQuery(props, { variant: "neon", disabled: "yes", label: 3, colour: "red" })).toBe("");
  });
});
