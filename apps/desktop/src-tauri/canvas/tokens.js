// The token pages in the Design system section: what the core found in the
// checkout (design_tokens, with no agent), laid out per category, and the
// before and after a person edits before saying yes. Pure, so it's tested
// on its own (tokens.test.js); canvas.html draws it.

const TOKEN_CATEGORIES = ["colour", "typography", "spacing", "radius", "shadow"];
const TOKEN_LABELS = { colour: "Colours", typography: "Typography", spacing: "Spacing", radius: "Radius", shadow: "Shadows" };
const CATEGORY_STATUS = { good: "Good", needs_work: "Needs work", none: "No tokens" };
const VALUE_STATUS = { tokenised: "Token", hard_coded: "Hard-coded", near_duplicate: "Near-duplicate" };
// The config keys each category reads, for what couldn't be read.
const CONFIG_KEYS = {
  colour: ["colors"],
  typography: ["fontFamily", "fontSize", "fontWeight", "lineHeight", "letterSpacing"],
  spacing: ["spacing"],
  radius: ["borderRadius"],
  shadow: ["boxShadow"],
};
const TOKEN_NAME = /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/;

const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
const categoryReport = (report, category) => report?.analysis?.categories?.find((each) => each.category === category) ?? null;
const tokenisedShare = (summary) => (summary?.uses ? Math.round((100 * summary.tokenised) / summary.uses) : null);

/** Every value on a category's page: its tokens first, then the values that bypass them, most-used first. */
const valueRows = (report, category) => {
  const usages = (report?.usages ?? []).filter((usage) => usage.category === category);
  const byId = new Map(usages.map((usage) => [usage.id, usage]));
  const defined = (report?.tokens ?? []).filter((token) => token.category === category);
  const names = new Set(defined.map((token) => token.name));
  const labelOf = (id) => (id?.startsWith("token:") ? id.slice("token:".length) : (byId.get(id)?.value ?? id));
  const byCount = (a, b) => b.count - a.count;
  const tokens = defined.map((token) => ({
    id: `token:${token.name}`,
    label: token.name,
    kind: token.kind,
    state: "tokenised",
    status: VALUE_STATUS.tokenised,
    light: token.light,
    dark: token.dark,
    count: token.count,
    places: byId.get(`token:${token.name}`)?.places ?? [],
    file: token.file,
    line: token.line,
    of: null,
    usage: byId.get(`token:${token.name}`) ?? null,
  }));
  const defaults = usages
    .filter((usage) => usage.status.kind === "tokenised" && !names.has(usage.status.token))
    .sort(byCount)
    .map((usage) => ({
      id: usage.id,
      label: usage.value,
      kind: usage.kind,
      state: "tokenised",
      status: VALUE_STATUS.tokenised,
      light: null,
      dark: null,
      count: usage.count,
      places: usage.places,
      file: null,
      line: null,
      of: null,
      usage,
    }));
  const literals = usages
    .filter((usage) => usage.status.kind !== "tokenised")
    .sort(byCount)
    .map((usage) => ({
      id: usage.id,
      label: usage.value,
      kind: usage.kind,
      state: usage.status.kind,
      status: VALUE_STATUS[usage.status.kind],
      light: usage.value,
      dark: null,
      count: usage.count,
      places: usage.places,
      file: null,
      line: null,
      of: usage.status.kind === "near_duplicate" ? labelOf(usage.status.of) : null,
      ofId: usage.status.kind === "near_duplicate" ? usage.status.of : null,
      usage,
    }));
  return [...tokens, ...defaults, ...literals];
};

/** The Tokens group under the components: each category, how many values it has, and how much is tokenised. */
globalThis.tokenRows = (report) => {
  if (!report) return [];
  return TOKEN_CATEGORIES.map((category) => {
    const summary = categoryReport(report, category);
    const share = tokenisedShare(summary);
    return {
      category,
      label: TOKEN_LABELS[category],
      count: valueRows(report, category).length,
      adoption: share === null ? "" : `${share}% tokenised`,
      status: summary?.status ?? "none",
    };
  });
};

/** The proposal for a category with the person's edits: renamed, values unmerged into their own tokens, and dropped. */
const editedProposal = (report, category, edits) => {
  const usages = new Map((report?.usages ?? []).map((usage) => [usage.id, usage]));
  const names = edits?.names ?? {};
  const unmerged = edits?.unmerged ?? [];
  const dropped = new Set(edits?.dropped ?? []);
  const tokens = (report?.analysis?.proposal ?? [])
    .filter((token) => token.category === category)
    .map((token) => ({ ...token, name: names[token.id] ?? token.name, folds: [...token.folds] }));
  const reserved = reservedNames(report, category);
  const split = [];
  for (const id of unmerged) {
    const from = tokens.find((token) => token.folds.indexOf(id) > 0 || (token.existing && token.folds.includes(id)));
    const usage = usages.get(id);
    if (!from || !usage) continue;
    from.folds = from.folds.filter((fold) => fold !== id);
    const taken = new Set([...tokens, ...split].map((token) => `${token.kind ?? ""}:${token.name}`));
    const free = (name) => !taken.has(`${from.kind ?? ""}:${name}`) && !reserved.has(`${from.kind ?? ""}:${name}`);
    let n = 2;
    while (!free(`${from.name}-${n}`)) n += 1;
    // A value only used in dark mode is the dark one; its mirror is for light.
    const colour = category === "colour";
    const mirrored = colour ? (usage.mirrored ?? null) : null;
    split.push({
      id,
      name: names[id] ?? `${from.name}-${n}`,
      category,
      kind: from.kind,
      light: colour && usage.dark && mirrored ? mirrored : usage.value,
      dark: colour && usage.dark && mirrored ? usage.value : mirrored,
      folds: [id],
      existing: null,
    });
  }
  return [...tokens, ...split]
    .filter((token) => !dropped.has(token.id))
    .map((token) => ({ ...token, foldIds: token.folds, folds: token.folds.map((id) => usages.get(id)?.value ?? id) }));
};

/**
 * The names a new token in a category can't take, checked as `kind:name`: the project or Tailwind already has them.
 * In a Tailwind project that's also every whole-number spacing name (`--spacing-13` would change `p-13`), as the core says.
 */
const reservedNames = (report, category) => {
  const listed = new Set(
    (report?.analysis?.reserved ?? []).filter((each) => each.category === category).map((each) => `${each.kind ?? ""}:${each.name}`),
  );
  const steps = category === "spacing" && Boolean(report?.analysis?.wholeSpacingReserved);
  return { has: (key) => listed.has(key) || (steps && /^:\d+$/.test(key)) };
};

/** What's wrong with the proposal as edited, in a line, or "" when it can be added. */
const proposalProblem = (tokens, reserved) => {
  const writing = tokens.filter((token) => !token.existing);
  if (!writing.length) return "Nothing to add.";
  if (writing.some((token) => !token.name.trim())) return "Every token needs a name.";
  const odd = writing.find((token) => !TOKEN_NAME.test(token.name));
  if (odd) return `${odd.name}: use lowercase letters, digits and dashes.`;
  const taken = writing.find((token) => reserved.has(`${token.kind ?? ""}:${token.name.trim()}`));
  if (taken) return `${taken.name.trim()} is already a token. Pick another name.`;
  const seen = new Set();
  for (const token of tokens) {
    const key = `${token.kind ?? ""}:${token.name}`;
    if (seen.has(key)) return `Two tokens are named ${token.name}.`;
    seen.add(key);
  }
  return "";
};

/** A category's page: its values, a line on how it's doing, notes, and the before and after where it needs one. */
globalThis.tokenPageView = (report, category, edits) => {
  const summary = categoryReport(report, category);
  const values = valueRows(report, category);
  const tokens = values.filter((row) => row.state === "tokenised").length;
  const literals = values.filter((row) => row.state !== "tokenised");
  const share = tokenisedShare(summary);
  const line = [
    `${plural(tokens, "token")} and ${plural(literals.length, "hard-coded value")}.`,
    ...(share === null ? [] : [`${share}% of ${summary.uses} uses are tokenised.`]),
  ].join(" ");
  const notes = [];
  if (category === "colour" && report?.analysis?.singleMode) {
    const mode = { light: "light mode only", dark: "dark mode only" }[report.modes] ?? "no light or dark mode";
    notes.push(`This app has ${mode}. Dark values are proposed by mirroring lightness.`);
  }
  if (category === "typography") notes.push("Samples use each font's name, so a web font the canvas hasn't loaded shows in a fallback.");
  const keys = CONFIG_KEYS[category] ?? [];
  const unread = (report?.unread ?? []).filter(
    (each) => each.key === "theme" || each.key === "theme.extend" || keys.some((key) => each.key.split(".").includes(key)),
  );
  if (unread.length) {
    notes.push(`Not read without running the config: ${unread.map((each) => `${each.key} (${each.file}:${each.line})`).join(", ")}.`);
  }
  if (report?.truncated) notes.push("This repository has more files than MergeTray reads, so some values may be missing.");
  let compare = null;
  const proposal = editedProposal(report, category, edits);
  if (summary?.status !== "good" && (literals.length || proposal.length)) {
    // What's there now, grouped by what each folds into.
    const keepers = literals.filter((row) => row.state !== "near_duplicate");
    const now = keepers.map((keeper) => ({ keeper, members: literals.filter((row) => row.ofId === keeper.id) }));
    for (const token of values.filter((row) => row.state === "tokenised")) {
      const members = literals.filter((row) => row.ofId === token.id);
      if (members.length) now.push({ keeper: token, members });
    }
    const problem = proposalProblem(proposal, reservedNames(report, category));
    compare = { now, system: proposal, problem, button: "Turn this into your design system?", disabled: Boolean(problem) };
  }
  return {
    title: TOKEN_LABELS[category],
    status: CATEGORY_STATUS[summary?.status ?? "none"],
    state: summary?.status ?? "none",
    line,
    notes,
    values,
    compare,
  };
};

/** The tokens to send when the person says yes: the new ones, as they approved them. */
globalThis.approvedTokens = (system) =>
  (system ?? [])
    .filter((token) => !token.existing)
    .map((token) => ({ name: token.name.trim(), category: token.category, kind: token.kind ?? null, light: token.light, dark: token.dark ?? null }));

/** What the page is asked to outline on the current screen for a value, or null where it has none to match. */
globalThis.highlightAsk = (usage) =>
  usage && usage.status?.kind !== "tokenised" ? { type: "highlight", category: usage.category, kind: usage.kind ?? null, value: usage.value } : null;
