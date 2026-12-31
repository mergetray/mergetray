// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import "./system.js";

const offer = (sniff, selected) => globalThis.designOffer(sniff, selected);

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

  it("offers to create a design system when a recognized stack has no components", () => {
    expect(offer({ stack: "Next.js", count: 0, names: [] })).toEqual({
      title: "Create your design system",
      line: "An agent will write a starter set of components for this Next.js app.",
      button: "Get started",
      ask: "create",
    });
  });

  it("says when the stack isn't recognized instead of offering to create components", () => {
    expect(offer({ stack: null, count: 0, names: [] })).toEqual({
      title: "Stack not recognized",
      line: "MergeTray didn't recognize a UI framework in this repository.",
      button: null,
      ask: null,
    });
    expect(offer(null)).toEqual({
      title: "Stack not recognized",
      line: "MergeTray didn't recognize a UI framework in this repository.",
      button: null,
      ask: null,
    });
  });

  it("defaults to shared component packages in a monorepo and lets the person add others", () => {
    const monorepo = {
      stack: "Next.js",
      count: 679,
      names: ["Button", "Card"],
      packages: [
        {
          path: "packages/components",
          stack: "React",
          count: 22,
          names: ["Button", "Card"],
          components: [{ name: "Button", folder: "components" }],
          shared: true,
        },
        {
          path: "apps/legacy",
          stack: "React",
          count: 268,
          names: ["OldModal"],
          components: [{ name: "OldModal", folder: "components" }],
          shared: false,
        },
        {
          path: "apps/next",
          stack: "Next.js",
          count: 389,
          names: ["Hero"],
          components: [{ name: "Hero", folder: "components" }],
          shared: false,
        },
      ],
    };

    expect(globalThis.defaultPackages(monorepo)).toEqual(["packages/components"]);
    expect(offer(monorepo)).toEqual({
      title: "We found 22 components",
      line: "Turn your existing components into a visual design system in MergeTray.",
      points: POINTS,
      button: "Build component library",
      ask: "describe",
      disabled: false,
      selected: ["packages/components"],
      packages: [
        { path: "packages/components", stack: "React", count: 22, shared: true, selected: true },
        { path: "apps/legacy", stack: "React", count: 268, shared: false, selected: false },
        { path: "apps/next", stack: "Next.js", count: 389, shared: false, selected: false },
      ],
    });

    // Adding another package updates the count and selection.
    const expanded = offer(monorepo, ["packages/components", "apps/next"]);
    expect(expanded.title).toBe("We found 411 components");
    expect(expanded.selected).toEqual(["packages/components", "apps/next"]);
    expect(expanded.disabled).toBe(false);

    // Unchecking every package disables building rather than offering Create.
    const noneSelected = offer(monorepo, []);
    expect(noneSelected.ask).toBe("describe");
    expect(noneSelected.disabled).toBe(true);
    expect(noneSelected.selected).toEqual([]);
    expect(noneSelected.title).not.toBe("Create your design system");

    // Scoped sniff narrows progress to the selected packages.
    const scoped = globalThis.scopedSniff(monorepo, ["packages/components"]);
    expect(scoped.count).toBe(22);
    expect(scoped.components).toEqual([{ name: "Button", folder: "components" }]);
  });

  it("selects all packages with components by default when a monorepo has no shared package", () => {
    const monorepo = {
      stack: "Next.js",
      count: 20,
      names: ["Nav", "Banner"],
      packages: [
        { path: "apps/admin", stack: "React", count: 8, names: ["Banner"], components: [], shared: false },
        { path: "apps/web", stack: "Next.js", count: 12, names: ["Nav"], components: [], shared: false },
      ],
    };
    expect(globalThis.defaultPackages(monorepo)).toEqual(["apps/admin", "apps/web"]);
    expect(offer(monorepo).title).toBe("We found 20 components");
    expect(offer(monorepo).selected).toEqual(["apps/admin", "apps/web"]);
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
  const working = (more) => ({ sessionId: "s1", kind: "describe", state: "working", line: "Reading button.tsx", error: null, landed: [], ...more });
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
    const shown = view(working({ kind: "create", landed: [landed("Button")] }), [], { stack: "Next.js", count: 0, names: [], components: [] });
    expect(shown.counter).toBe("1 written");
    expect(shown.total).toBe(null);
    expect(shown.rows.filter((row) => row.state === "placeholder")).toEqual([{ name: "", folder: "", state: "placeholder" }]);
    expect(view(working({ kind: "create" })).counter).toBe("");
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
    expect(view(working({ kind: "create", landed: ["A", "B", "C", "D", "E"].map((name) => landed(name)) })).lit).toBe(4);
  });

  it("names the work and the line, with a line before the agent has said anything", () => {
    expect(view(working({})).title).toBe("Building component library");
    expect(view(working({ kind: "create" })).title).toBe("Creating your design system");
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

describe("a component's props as the library describes them", () => {
  const good = {
    size: { type: "select", options: ["sm", "md", "lg"], default: "md" },
    disabled: { type: "boolean", default: false },
    label: { type: "text", default: "Save" },
  };

  it("finds nothing wrong with props of known types and fitting defaults", () => {
    expect(globalThis.propsProblem(good)).toBe("");
    expect(globalThis.propsProblem(undefined)).toBe("");
    expect(globalThis.propsProblem({})).toBe("");
    expect(globalThis.propsProblem({ size: { type: "select", options: ["sm"] } })).toBe("");
  });

  it("says which prop is wrong, and how", () => {
    expect(globalThis.propsProblem({ size: { type: "select", options: { sm: "Small", lg: "Large" } } })).toBe(
      "size: options should be a list of text.",
    );
    expect(globalThis.propsProblem({ size: { type: "select", options: ["sm", 2] } })).toBe(
      "size: options should be a list of text.",
    );
    expect(globalThis.propsProblem({ size: { type: "select", options: ["sm"], default: "xl" } })).toBe(
      "size: the default isn't one of its options.",
    );
    expect(globalThis.propsProblem({ disabled: { type: "boolean", default: "no" } })).toBe(
      "disabled: the default should be true or false.",
    );
    expect(globalThis.propsProblem({ label: { type: "text", default: 3 } })).toBe("label: the default should be text.");
    expect(globalThis.propsProblem({ tone: { type: "color" } })).toBe("tone: unknown type “color”.");
    expect(globalThis.propsProblem({ tone: "red" })).toBe("tone: unknown type.");
    expect(globalThis.propsProblem(["size"])).toBe("props should name each prop.");
    expect(globalThis.propsProblem("size")).toBe("props should name each prop.");
  });

  // At the library's boundary: a component with props that can't be read
  // keeps its place, without props, and says why.
  it("sets aside props it can't read when the library loads", () => {
    const bad = { size: { type: "select", options: { sm: "Small" } } };
    expect(
      globalThis.checkLibrary([
        { name: "Button", folder: "ui", props: good },
        { name: "Badge", folder: "ui", props: bad },
      ]),
    ).toEqual([
      { name: "Button", folder: "ui", props: good, propsProblem: "" },
      { name: "Badge", folder: "ui", props: {}, propsProblem: "size: options should be a list of text." },
    ]);
  });

  it("drops entries that aren't components", () => {
    expect(globalThis.checkLibrary([null, "Button", { folder: "ui" }, { name: "Card", folder: "ui" }])).toEqual([
      { name: "Card", folder: "ui", props: {}, propsProblem: "" },
    ]);
    expect(globalThis.checkLibrary({ name: "Card" })).toEqual([]);
  });

  it("reads a library answer and treats null or anything without a component list as no design system", () => {
    const bad = { size: { type: "select", options: { sm: "Small" } } };
    expect(
      globalThis.parseLibrary(
        JSON.stringify({
          components: [
            { name: "Button", folder: "ui", props: good },
            { name: "Badge", folder: "ui", props: bad },
          ],
        }),
      ),
    ).toEqual([
      { name: "Button", folder: "ui", props: good, propsProblem: "" },
      { name: "Badge", folder: "ui", props: {}, propsProblem: "size: options should be a list of text." },
    ]);
    for (const answer of [
      "null",
      "true",
      "42",
      '"not a library"',
      "[]",
      '[{"name":"Button"}]',
      "{}",
      '{"components":null}',
      '{"components":"Button"}',
      '{"components":{}}',
      "",
      "<!doctype html><html><body>Not found</body></html>",
      "{not json",
      null,
      undefined,
    ]) {
      expect(globalThis.parseLibrary(answer)).toEqual([]);
    }
  });

  it("doesn't throw on malformed props in its other helpers", () => {
    const options = { sm: "Small" };
    expect(globalThis.propControl({ type: "select", options })).toBe("segmented");
    expect(globalThis.propSummary({ type: "select", options })).toBe("");
    expect(globalThis.propsQuery({ size: { type: "select", options } }, { size: "sm" })).toBe("");
    expect(globalThis.propsQuery("size", { 0: "s" })).toBe("");
    expect(globalThis.propsQuery([{ type: "text" }], { 0: "s" })).toBe("");
  });
});

describe("focus after a prop's control is drawn again", () => {
  const draw = () => {
    document.body.innerHTML = `<div id="props">
      <div class="prop-control" data-prop="size" data-kind="segmented"><div class="seg" role="radiogroup">
        <button role="radio" aria-checked="false">sm</button><button role="radio" aria-checked="true">lg</button></div></div>
      <div class="prop-control" data-prop="variant" data-kind="menu"><button class="prop-menu">ghost</button></div>
      <div class="prop-control" data-prop="disabled" data-kind="switch"><button class="switch" role="switch"></button></div>
      <div class="prop-control" data-prop="label" data-kind="text"><div class="field"><input /></div></div>
    </div>`;
    return document.getElementById("props");
  };

  it("focuses the new control for the same prop", () => {
    const box = draw();
    expect(globalThis.focusProp(box, "size", "segmented")).toBe(true);
    expect(document.activeElement?.textContent).toBe("lg");
    expect(globalThis.focusProp(box, "variant", "menu")).toBe(true);
    expect(document.activeElement?.className).toBe("prop-menu");
    expect(globalThis.focusProp(box, "disabled", "switch")).toBe(true);
    expect(document.activeElement?.className).toBe("switch");
  });

  it("leaves focus be when the prop is gone, or shown another way", () => {
    const box = draw();
    expect(globalThis.focusProp(box, "colour", "menu")).toBe(false);
    expect(globalThis.focusProp(box, "variant", "switch")).toBe(false);
    expect(document.activeElement).toBe(document.body);
  });

  const page = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "canvas.html"), "utf8");
  it("puts focus back on the replacement after a choice, and not while typing", () => {
    expect(page).toMatch(/function setProp\(name, value, later = false, refocus = false\) \{[\s\S]{0,400}drawProps\(\);\s*if \(refocus\) focusProp\(\$\("props"\), name, /);
    expect(page).toMatch(/if \(later\) \{\s*propTyping = setTimeout\(open, 300\);\s*return;/);
    expect(page).toMatch(/setProp\(name, option, false, true\);\s*\}\);/);
    expect(page).toMatch(/setProp\(name, next, false, true\);\s*\}\);/);
    expect(page).toMatch(/setProp\(name, value !== true, false, true\)/);
    expect(page).not.toMatch(/button\.focus\(\);\s*\}\);\s*return item;/);
  });
});

describe("the library as the canvas reads it", () => {
  const page = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "canvas.html"), "utf8");
  it("parses and checks the library body without failing on non-library answers", () => {
    expect(page).toMatch(/if \(answer\.ok\) found = parseLibrary\(await answer\.text\(\)\);/);
  });
  it("says what's wrong with props it set aside, in their place", () => {
    expect(page).toMatch(/if \(entry\.propsProblem\)[\s\S]{0,200}"props-problem"/);
  });
});
