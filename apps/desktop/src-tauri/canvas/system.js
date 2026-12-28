// What the design system section offers before any agent runs, from
// MergeTray's own look at the checkout (design_sniff in the core): build with
// the components the repo has, or create some when it has none.
globalThis.designOffer = (sniff) => {
  const count = sniff?.count ?? 0;
  if (count === 0) {
    return {
      title: "Create your design system",
      line: `An agent will write a starter set of components${sniff?.stack ? ` for this ${sniff.stack} app` : ""}.`,
      button: "Get started",
      ask: "create",
    };
  }
  // What building the library does, and what it gives.
  const one = count === 1;
  return {
    title: `We found ${count} component${one ? "" : "s"}`,
    line: `Turn your existing component${one ? "" : "s"} into a visual design system in MergeTray.`,
    points: ["Edit components and their variants on the canvas.", "Create new components and add them to your screens."],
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
globalThis.propControl = (prop) => {
  if (prop?.type === "boolean") return "switch";
  if (prop?.type !== "select") return "text";
  const options = prop.options ?? [];
  return options.length <= SEGMENTS && options.join("").length <= SEGMENT_LETTERS ? "segmented" : "menu";
};
globalThis.propSummary = (prop) =>
  prop?.type === "select" ? (prop.options ?? []).join(", ") : prop?.type === "boolean" ? "on, off" : "text";
/** `props=<JSON>` with the values chosen that differ from their defaults and that the prop has; "" for none. */
globalThis.propsQuery = (props, values) => {
  const chosen = {};
  for (const [name, prop] of Object.entries(props ?? {})) {
    if (!(name in (values ?? {}))) continue;
    const value = values[name];
    const fits =
      prop?.type === "select"
        ? (prop.options ?? []).includes(value)
        : prop?.type === "boolean"
          ? typeof value === "boolean"
          : typeof value === "string";
    if (fits && value !== prop?.default) chosen[name] = value;
  }
  return Object.keys(chosen).length ? `props=${encodeURIComponent(JSON.stringify(chosen))}` : "";
};
