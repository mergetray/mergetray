/**
 * The exploded module's variants: one assembly, with line art and part names
 * for the tab whose empty state it sits in.
 */
import { ICONS, PLATES, type Art, type Plate } from "./pen";

/** A part's name and its one-line description, shown on hover. */
export type PartInfo = readonly [name: string, line: string];

/** Parts that every variant names the same way. */
type CommonPart = "top" | "housing" | "bottom" | "clip" | "screws";
/** Parts each variant names for itself. */
type ThemePart =
  | "panel"
  | "stack0"
  | "stack1"
  | "stack2"
  | "core"
  | "brace"
  | "port"
  | "cube0"
  | "cube1"
  | "cube2"
  | "board"
  | "cart0"
  | "cart1"
  | "cart2";
export type PartKey = CommonPart | ThemePart;

export interface ModuleTheme {
  /** Art on the top cover. */
  top: Art;
  /** The plate under the top cover, and the three stacked under it. */
  panel: Plate;
  stack: readonly [Plate, Plate, Plate];
  core: Art;
  /** The side braces. */
  brace: Art;
  /** The front plate. */
  port: Plate;
  nodes: readonly [Art, Art, Art];
  carts: readonly [Art, Art, Art];
  info: Readonly<Record<ThemePart, PartInfo>>;
  /** New names for parts that every variant otherwise names the same way. */
  common?: Readonly<Partial<Record<CommonPart, PartInfo>>>;
  /** Art on the housing's front and the logic board, in place of the usual hardware. */
  front?: Art;
  board?: Art;
  /** Heights of the panel and the plates under it when apart, and the gap that opens under a hovered one. */
  spacing?: { readonly y: readonly [number, number, number, number]; readonly gap: number };
}

/** Plate sizes in scene units, shared with the scene's geometry. */
export const PLATE_SIZES = {
  panel: [2.7, 1.7],
  stack: [2.6, 1.65],
  port: [1.45, 0.44],
} as const;

const COMMON_INFO: Readonly<Record<CommonPart, PartInfo>> = {
  top: ["Top Cover", "6061 aluminum · 1.8 mm"],
  housing: ["Housing", "Machined · 4 mounting posts"],
  bottom: ["Bottom Cover", "Vented · 4 standoffs"],
  clip: ["Retaining Clip", "Spring steel"],
  screws: ["M3 Screws", "Hex head · 8 mm"],
};

const COMMON_PARTS = Object.keys(COMMON_INFO);
const isCommon = (key: PartKey): key is CommonPart => COMMON_PARTS.includes(key);

export function partInfo(theme: ModuleTheme, key: PartKey): PartInfo {
  return isCommon(key) ? (theme.common?.[key] ?? COMMON_INFO[key]) : theme.info[key];
}

export const MODULE_THEMES = {
  code: {
    top: ICONS.code,
    panel: PLATES.codePanel,
    stack: [PLATES.code(11), PLATES.code(23), PLATES.code(5)],
    core: ICONS.code,
    brace: ICONS.brace,
    port: PLATES.ports([ICONS.ethernet, ICONS.usbc, ICONS.usba]),
    nodes: [ICONS.tri, ICONS.tri, ICONS.tri],
    carts: [ICONS.db, ICONS.cloud, ICONS.doc],
    info: {
      panel: ["Shell History of Shame", "git push --force ×14"],
      stack0: ["Legacy Code (Load-Bearing)", "Remove and the building falls."],
      stack1: ["TODO: Refactor", "Added 2019. Still pending."],
      stack2: ["Borrowed From Stack Overflow", "Accepted answer, 2011."],
      core: ["Rubber Duck Processor", "Listens. Never judges."],
      brace: ["Curly Brace Stabilizer", "Settles the same-line debate."],
      port: ["I/O Plate", "RJ45 · USB-C · USB-A"],
      cube0: ["left-pad", "Critical infrastructure."],
      cube1: ["is-even", "Depends on is-odd."],
      cube2: ["is-odd", "Depends on is-even."],
      board: ["Spaghetti Board", "Al dente."],
      cart0: ["Production Database", "Do not touch. You touched it."],
      cart1: ["Someone Else’s Computer", "a.k.a. the cloud."],
      cart2: ["README", "Last updated: never."],
    },
  },
  build: {
    top: ICONS.playWindow,
    panel: PLATES.browser,
    stack: [PLATES.buildLog, PLATES.progress, PLATES.wireframe],
    core: ICONS.play,
    brace: ICONS.gear,
    port: PLATES.ports([ICONS.monitor, ICONS.tablet, ICONS.phone], 0.6),
    nodes: [ICONS.check, ICONS.cross, ICONS.refresh],
    carts: [ICONS.pkg, ICONS.globe, ICONS.term],
    info: {
      panel: ["Works On My Machine Display", "Renders perfectly. Locally."],
      stack0: ["Wall of Yellow Warnings", "Safe to ignore, historically."],
      stack1: ["99% Progress Bar", "Estimated time remaining: yes."],
      stack2: ["Layout Shift Generator", "Moves the button right as you click it."],
      core: ["Hot Reload Reactor", "Saves 2 seconds, 400 times a day."],
      brace: ["Config Cog", "Contains YAML. Handle with gloves."],
      port: ["I/O Plate", "Desktop · tablet · phone"],
      cube0: ["Green Check (Unverified)", "Passed. Nobody knows why."],
      cube1: ["Flaky Test", "Fails on Tuesdays."],
      cube2: ["Have You Tried Restarting It", "Fixes 80% of issues."],
      board: ["Dependency Tree", "Do not look directly at it."],
      cart0: ["node_modules (Compressed)", "Physics says this shouldn’t fit."],
      cart1: ["The Edge", "Somewhere. Probably fast."],
      cart2: ["build.sh", "Nobody remembers writing this."],
    },
  },
  pullRequest: {
    top: (p) => p.at(0, 0, 1.7, ICONS.pullRequest),
    panel: PLATES.prPage,
    stack: [PLATES.diff, PLATES.review, PLATES.checks],
    core: ICONS.merge,
    brace: ICONS.branch,
    port: PLATES.ports([ICONS.check, ICONS.comment, ICONS.cross], 0.6),
    nodes: [ICONS.check, ICONS.pending, ICONS.cross],
    carts: [ICONS.commit, ICONS.branch, ICONS.doc],
    info: {
      panel: ["LGTM Generator", "Reviewed in 4 seconds."],
      stack0: ["+12,480 −3,104", "“Small refactor.”"],
      stack1: ["Nit Collection", "47 nits. 0 blockers."],
      stack2: ["Required Checks", "Required by someone, once."],
      core: ["Merge Conflict Resolver", "Picks “theirs.” Always."],
      brace: ["Long-Lived Branch", "Last rebased in March."],
      port: ["Review Plate", "Approve · comment · request changes"],
      cube0: ["Approved", "Rubber stamp, mint condition."],
      cube1: ["Review Pending", "Reviewer is “on it.”"],
      cube2: ["Changes Requested", "Nit: rename x to x2."],
      board: ["Merge Queue", "You are number 14."],
      cart0: ["WIP Commit", "Message: “wip”."],
      cart1: ["feature/final-v2-real", "Third time lucky."],
      cart2: ["PR Template", "Every box ticked. None read."],
    },
  },
  workflows: {
    top: (p) => p.at(0, 0, 1.5, ICONS.flow),
    panel: PLATES.canvas,
    stack: [PLATES.runs, PLATES.schedule, PLATES.prompt],
    core: ICONS.bolt,
    brace: ICONS.clock,
    port: PLATES.ports([ICONS.bolt, ICONS.clock, ICONS.diamond, ICONS.play], 0.5),
    nodes: [ICONS.diamond, ICONS.bolt, ICONS.check],
    carts: [ICONS.doc, ICONS.refresh, ICONS.term],
    info: {
      panel: ["Automation Canvas", "Saves 5 minutes. Took 3 days."],
      stack0: ["Run History", "Succeeded. Then didn’t."],
      stack1: ["Cron Schedule", "0 9 * * 1. Nobody remembers why."],
      stack2: ["Task Prompt", "“Be thorough, but quick.”"],
      core: ["Trigger Coil", "Fires on every event. Including this one."],
      brace: ["Timer Module", "Runs at 3 a.m. for reasons."],
      port: ["Control Plate", "Trigger · schedule · condition · run"],
      cube0: ["If/Else Junction", "Both branches say TODO."],
      cube1: ["Webhook", "Arrives twice, or not at all."],
      cube2: ["Success Marker", "Exit code 0. Trust it."],
      board: ["Event Bus", "Standing room only."],
      cart0: ["Task Definition", "Version 12. Diff: one comma."],
      cart1: ["Retry Policy", "Try, try, try again."],
      cart2: ["Runner Shell", "set -e and hope."],
    },
  },
} satisfies Record<string, ModuleTheme>;

export type ModuleThemeKey = keyof typeof MODULE_THEMES;
