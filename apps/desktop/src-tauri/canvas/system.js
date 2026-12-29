/** Workspace packages that have components, in the order the core reports them. */
globalThis.componentPackages = (sniff) =>
  (Array.isArray(sniff?.packages) ? sniff.packages : []).filter((pkg) => (pkg?.count ?? 0) > 0);

/** Default package paths in a monorepo: shared component packages when there
 * are any, otherwise every package that has components. */
globalThis.defaultPackages = (sniff) => {
  const pkgs = globalThis.componentPackages(sniff);
  if (!pkgs.length) return [];
  const shared = pkgs.filter((pkg) => pkg.shared);
  return (shared.length ? shared : pkgs).map((pkg) => pkg.path);
};

/** The sniff narrowed to `selectedPaths` in a monorepo, or `sniff` as-is for
 * a single-package repository. */
globalThis.scopedSniff = (sniff, selectedPaths) => {
  if (!sniff) return sniff;
  const pkgs = globalThis.componentPackages(sniff);
  if (!pkgs.length) return sniff;
  const picked = new Set(selectedPaths ?? globalThis.defaultPackages(sniff));
  const chosen = pkgs.filter((pkg) => picked.has(pkg.path));
  return {
    ...sniff,
    count: chosen.reduce((sum, pkg) => sum + (pkg.count ?? 0), 0),
    names: chosen.flatMap((pkg) => pkg.names ?? []).slice(0, 6),
    components: chosen.flatMap((pkg) => pkg.components ?? []),
  };
};

// What the design system section offers before any agent runs, from
// MergeTray's own look at the checkout (design_sniff in the core): build with
// the components the repo has, create some when a recognized stack has none,
// or say when no UI framework was recognized.
const OFFER_POINTS = [
  "Edit components and their variants on the canvas.",
  "Create new components and add them to your screens.",
];
globalThis.designOffer = (sniff, selectedPaths) => {
  if (!sniff?.stack) {
    return {
      title: "Stack not recognized",
      line: "MergeTray didn't recognize a UI framework in this repository.",
      button: null,
      ask: null,
    };
  }
  const pkgs = globalThis.componentPackages(sniff);
  if (pkgs.length) {
    const picked = new Set(selectedPaths ?? globalThis.defaultPackages(sniff));
    const packages = pkgs.map((pkg) => ({
      path: pkg.path,
      stack: pkg.stack,
      count: pkg.count,
      shared: Boolean(pkg.shared),
      selected: picked.has(pkg.path),
    }));
    const selected = packages.filter((pkg) => pkg.selected).map((pkg) => pkg.path);
    const count = packages.reduce((sum, pkg) => sum + (pkg.selected ? pkg.count : 0), 0);
    if (count === 0) {
      return {
        title: "Choose packages to include",
        line: "Select at least one package to build your component library.",
        points: OFFER_POINTS,
        button: "Build component library",
        ask: "describe",
        disabled: true,
        selected,
        packages,
      };
    }
    const one = count === 1;
    return {
      title: `We found ${count} component${one ? "" : "s"}`,
      line: `Turn your existing component${one ? "" : "s"} into a visual design system in MergeTray.`,
      points: OFFER_POINTS,
      button: "Build component library",
      ask: "describe",
      disabled: false,
      selected,
      packages,
    };
  }
  const count = sniff.count ?? 0;
  if (count === 0) {
    return {
      title: "Create your design system",
      line: `An agent will write a starter set of components for this ${sniff.stack} app.`,
      button: "Get started",
      ask: "create",
    };
  }
  // What building the library does, and what it gives.
  const one = count === 1;
  return {
    title: `We found ${count} component${one ? "" : "s"}`,
    line: `Turn your existing component${one ? "" : "s"} into a visual design system in MergeTray.`,
    points: OFFER_POINTS,
    button: "Build component library",
    ask: "describe",
  };
};

// The order the design system is listed in, while it fills in and after:
// the ui folder first, then the others, each by name. The same order both
// times, so a row stays where it is as its component lands.
const folderRank = (folder) => (folder === "ui" ? 0 : 1);
globalThis.designOrder = (entries) =>
  [...entries].sort(
    (a, b) => folderRank(a.folder) - folderRank(b.folder) || a.folder.localeCompare(b.folder) || a.name.localeCompare(b.name),
  );

// While an agent writes the design system: every component MergeTray found
// is listed, in its place (sniff). Each fills in as its *.design.tsx lands in
// the checkout (progress, from the core): warming up until the page's own
// server lists it, then live (library). `donePolls` is how many times the
// canvas has asked since the agent was done: after SERVE_WAIT of those, what
// the page's server still doesn't list is left as not served, and the canvas
// stops asking.
const SERVE_WAIT = 30;
globalThis.designProgressView = ({ progress, library, sniff, donePolls = 0 }) => {
  const state = progress?.state ?? "working";
  const creating = progress?.creating === true;
  const working = ["working", "waiting", "restarting"].includes(state);
  const key = (name) => name.toLowerCase();
  const rows = new Map();
  for (const { name, folder } of library ?? []) rows.set(key(name), { name, folder, state: "live" });
  for (const { name, folder } of progress?.landed ?? []) {
    if (!rows.has(key(name))) rows.set(key(name), { name, folder, state: "warming" });
  }
  const done = rows.size;
  const total = creating ? null : Math.max(sniff?.count ?? 0, done);
  let anonymous = [];
  if (working && creating) anonymous = [{ name: "", folder: "", state: "placeholder" }];
  else if (working) {
    // The rest still to come, in their places: as many as are left to land.
    const expected = sniff?.components ?? (sniff?.names ?? []).map((name) => ({ name, folder: "" }));
    let left = total - done;
    for (const { name, folder } of expected) {
      if (left <= 0) break;
      if (rows.has(key(name))) continue;
      rows.set(key(name), { name, folder, state: "placeholder" });
      left -= 1;
    }
  }
  let ordered = [...globalThis.designOrder([...rows.values()]), ...anonymous];
  const warming = ordered.some((row) => row.state === "warming");
  const finished = state === "done" && !warming;
  const stalled = state === "done" && warming && donePolls >= SERVE_WAIT;
  if (stalled) ordered = ordered.map((row) => (row.state === "warming" ? { ...row, state: "unserved" } : row));
  const lit = finished ? 4 : total ? Math.floor((4 * done) / total) : Math.min(4, done);
  return {
    title: creating ? "Creating your design system" : "Building component library",
    line: stalled
      ? "Done. The page's server doesn't list every component yet."
      : (progress?.line ?? "Starting the agent"),
    counter: total === null ? (done ? `${done} written` : "") : total ? `${done} of ${total}` : "",
    done,
    total,
    rows: ordered,
    lit,
    working,
    finished,
    stalled,
    error: state === "failed" ? (progress?.error ?? "The agent stopped without finishing.") : "",
  };
};

// A component's props, as `meta.props` describes them (the agent's brief):
// how each is chosen on the canvas, how it's summed up, and what the example
// page is asked to show. A few short options sit side by side; more open a menu.
const SEGMENTS = 4;
const SEGMENT_LETTERS = 24;
const isRecord = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
/** A select prop's options, or none when they aren't a list of text. */
const optionsOf = (prop) =>
  Array.isArray(prop?.options) && prop.options.every((option) => typeof option === "string") ? prop.options : [];
/** What's wrong with one prop's description, or "" when it can be shown. */
const propProblem = (name, prop) => {
  if (!isRecord(prop) || typeof prop.type !== "string") return `${name}: unknown type.`;
  const has = "default" in prop && prop.default !== undefined;
  if (prop.type === "select") {
    if (!Array.isArray(prop.options) || !prop.options.every((option) => typeof option === "string")) {
      return `${name}: options should be a list of text.`;
    }
    return has && !prop.options.includes(prop.default) ? `${name}: the default isn't one of its options.` : "";
  }
  if (prop.type === "boolean") return has && typeof prop.default !== "boolean" ? `${name}: the default should be true or false.` : "";
  if (prop.type === "text") return has && typeof prop.default !== "string" ? `${name}: the default should be text.` : "";
  return `${name}: unknown type “${prop.type}”.`;
};
/** What's wrong with a component's `meta.props`, in a line, or "" when every prop can be shown. */
globalThis.propsProblem = (props) => {
  if (props === undefined || props === null) return "";
  if (!isRecord(props)) return "props should name each prop.";
  for (const [name, prop] of Object.entries(props)) {
    const problem = propProblem(name, prop);
    if (problem) return problem;
  }
  return "";
};
/** The library as the page's server lists it, checked once as it loads: only
 * named components, and props only when every one can be shown. The rest
 * keep their place without props, and say why (`propsProblem`). */
globalThis.checkLibrary = (components) =>
  (Array.isArray(components) ? components : [])
    .filter((entry) => isRecord(entry) && typeof entry.name === "string" && entry.name)
    .map((entry) => {
      const propsProblem = globalThis.propsProblem(entry.props);
      const folder = typeof entry.folder === "string" ? entry.folder : "";
      return { ...entry, folder, props: propsProblem ? {} : (entry.props ?? {}), propsProblem };
    });
/** The library as `/mergetray/library.json` answers it: checked components, or
 * empty when the body isn't a component list (`null`, another JSON shape, or
 * non-JSON such as a fallback HTML page), treated as no design system. */
globalThis.parseLibrary = (body) => {
  if (typeof body !== "string") return [];
  let parsed;
  try {
    parsed = JSON.parse(body);
  } catch {
    return [];
  }
  return isRecord(parsed) ? globalThis.checkLibrary(parsed.components) : [];
};
globalThis.propControl = (prop) => {
  if (prop?.type === "boolean") return "switch";
  if (prop?.type !== "select") return "text";
  const options = optionsOf(prop);
  return options.length <= SEGMENTS && options.join("").length <= SEGMENT_LETTERS ? "segmented" : "menu";
};
globalThis.propSummary = (prop) =>
  prop?.type === "select" ? optionsOf(prop).join(", ") : prop?.type === "boolean" ? "on, off" : "text";
/** `props=<JSON>` with the values chosen that differ from their defaults and that the prop has; "" for none. */
globalThis.propsQuery = (props, values) => {
  const chosen = {};
  if (!isRecord(props) || !isRecord(values)) return "";
  for (const [name, prop] of Object.entries(props)) {
    if (!(name in values)) continue;
    const value = values[name];
    const fits =
      prop?.type === "select"
        ? optionsOf(prop).includes(value)
        : prop?.type === "boolean"
          ? typeof value === "boolean"
          : prop?.type === "text" && typeof value === "string";
    if (fits && value !== prop?.default) chosen[name] = value;
  }
  return Object.keys(chosen).length ? `props=${encodeURIComponent(JSON.stringify(chosen))}` : "";
};
/** Focuses `name`'s control in `box` (#props) once it's drawn again, when it's
 * still shown as `kind`: the chosen option of a segmented control, the menu's
 * button, the switch, or the text field. Whether it found one. */
globalThis.focusProp = (box, name, kind) => {
  const row = [...box.querySelectorAll(".prop-control")].find((each) => each.dataset.prop === name);
  if (!row || row.dataset.kind !== kind) return false;
  const target =
    kind === "segmented"
      ? (row.querySelector('[role="radio"][aria-checked="true"]') ?? row.querySelector('[role="radio"]'))
      : row.querySelector({ menu: ".prop-menu", switch: ".switch", text: "input" }[kind] ?? "input");
  target?.focus();
  return Boolean(target);
};
