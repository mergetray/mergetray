// The homepage's module. Apart, it's everything one piece of work needs, from
// planning at the top to monitoring. Together, it's MergeTray.
import { ICONS, PLATES } from "../desktop/src/lib/explodedModule/pen";

/** Cap height for every name but MergeTray's on the lid, which is 0.14. */
const NAME = 0.105;

const textWidth = (p, text, h) => p.constructor.textWidth(text, h);
const leftText = (p, text, x, y, h) =>
  p.text(text, x + textWidth(p, text, h) / 2, y, h);

/** A layer: its name along the front edge, where it shows between layers, and what happens there behind it. */
const stage = (name, icon, draw) => (p, w, h) => {
  const edge = -h / 2 + 0.28;
  p.line(-w / 2 + 0.2, edge, w / 2 - 0.2, edge);
  leftText(p, name, -0.98, edge - 0.14, NAME);
  p.at(0.9, edge - 0.14, 0.24, icon);
  draw(p, w, { top: h / 2 - 0.16, bottom: edge + 0.1 });
};

/** A heartbeat, for watching a release. */
const pulse = (p) => {
  p.poly([
    [-0.5, 0],
    [-0.2, 0],
    [-0.08, 0.3],
    [0.08, -0.3],
    [0.2, 0],
    [0.5, 0],
  ]);
};
/** A pointer, for starting something by hand. */
const pointer = (p) => {
  p.poly(
    [
      [-0.16, 0.3],
      [-0.16, -0.2],
      [-0.04, -0.09],
      [0.05, -0.29],
      [0.13, -0.25],
      [0.04, -0.06],
      [0.2, -0.05],
    ],
    true,
  );
};
const stop = (p) => {
  p.rect(0, 0, 0.38, 0.38);
};
/** The pull request mark, at the size of the other controls. */
const pullRequest = (p) => {
  p.at(0, 0, 0.85, ICONS.pullRequest);
};
const next = (p) => {
  p.circle(0, 0, 0.5, 36);
  p.line(-0.24, 0, 0.24, 0);
  p.poly([
    [0.04, 0.2],
    [0.24, 0],
    [0.04, -0.2],
  ]);
};

/** The goal, and what done means. */
const plan = stage("PLAN", ICONS.doc, (p, w, { bottom }) => {
  const x = -w / 2 + 0.3;
  p.line(x, bottom + 0.92, x + 0.9, bottom + 0.92);
  [1.3, 1.1, 1.5].forEach((length, i) => {
    const y = bottom + 0.14 + i * 0.24;
    p.rect(x + 0.07, y, 0.13, 0.13);
    if (i > 0) p.at(x + 0.07, y, 0.22, ICONS.check);
    p.line(x + 0.25, y, x + 0.25 + length, y);
  });
});

/** A change: lines taken out on the left, lines put in on the right. */
const build = stage("BUILD", ICONS.code, (p, w, { top, bottom }) => {
  p.line(0, top, 0, bottom);
  [0.8, 0.5, 0.9, 0.6, 0.75].forEach((length, i) => {
    const y = bottom + 0.1 + i * 0.2;
    const [before, after] = [-w / 2 + 0.3, 0.16];
    if (i % 2 === 1) p.line(before - 0.04, y, before + 0.04, y);
    p.line(before + 0.13, y, before + 0.1 + length * 0.9, y);
    if (i > 0 && i < 4)
      p.line(after - 0.04, y, after + 0.04, y).line(after, y - 0.04, after, y + 0.04);
    p.line(after + 0.13, y, after + 0.13 + length, y);
  });
});

/** A comment, its reply, and an approval. */
const review = stage("REVIEW", ICONS.comment, (p, w, { bottom }) => {
  const x = -w / 2 + 0.35;
  for (const [indent, y] of [
    [0, bottom + 0.7],
    [0.25, bottom + 0.22],
  ]) {
    p.at(x + indent, y, 0.36, ICONS.comment);
    p.rrect(x + indent + 0.82, y, 1.2, 0.32, 0.05);
    p.line(x + indent + 0.34, y + 0.05, x + indent + 1.25, y + 0.05);
    p.line(x + indent + 0.34, y - 0.06, x + indent + 0.9, y - 0.06);
  }
  p.circle(1, bottom + 0.46, 0.18, 28);
  p.at(1, bottom + 0.46, 0.65, ICONS.check);
});

/** Errors spike at the release, then settle. */
const monitor = stage("MONITOR", pulse, (p, w, { top, bottom }) => {
  const [x0, x1] = [-w / 2 + 0.3, w / 2 - 0.3];
  p.line(x0, top, x0, bottom).line(x0, bottom, x1, bottom);
  for (const y of [0.35, 0.7]) p.dash(x0, bottom + y, x1, bottom + y, 0.03, 0.07);
  p.poly([
    [x0, bottom + 0.2],
    [x0 + 0.35, bottom + 0.24],
    [x0 + 0.55, bottom + 0.82],
    [x0 + 0.72, bottom + 0.5],
    [x0 + 0.86, bottom + 0.62],
    [x0 + 1.1, bottom + 0.12],
    [x1 - 0.4, bottom + 0.1],
  ]);
  p.circle(x1 - 0.24, bottom + 0.16, 0.13, 22);
  p.at(x1 - 0.24, bottom + 0.16, 0.5, ICONS.check);
});

/** Steps branching out from the chip and joining again. */
const workflow = (p) => {
  const node = (x, y) => p.rrect(x, y, 0.36, 0.22, 0.05);
  node(-0.95, 0.1);
  p.at(-0.95, 0.1, 0.3, ICONS.bolt);
  p.line(-0.77, 0.1, -0.3, 0.1);
  node(0.8, 0.36);
  node(0.8, -0.12);
  p.cubic([0.3, 0.12], [0.5, 0.12], [0.42, 0.36], [0.62, 0.36]);
  p.cubic([0.3, 0.12], [0.5, 0.12], [0.42, -0.12], [0.62, -0.12]);
  p.at(0.8, 0.36, 0.28, ICONS.code);
  p.at(0.8, -0.12, 0.35, ICONS.check);
  p.text("WORKFLOW", 0, -0.66, NAME);
};

/** The name of an agent, on as many lines as it's given. Cartridge art is drawn at 0.42 scale. */
const agent = (...lines) => (p) => {
  const h = 0.09 / 0.42;
  lines.forEach((line, i) =>
    p.text(line, 0, ((lines.length - 1) / 2 - i) * h * 1.6, h),
  );
};

/** The stream's nameplate, which the controls cover when it's together, and a slot beside it. */
const front = (p) => {
  p.rrect(-0.6, 0, 0.8, 0.26, 0.05);
  p.text("STREAM", -0.6, 0, NAME);
  p.rrect(0.75, -0.05, 0.8, 0.26, 0.06).rrect(0.75, -0.05, 0.66, 0.12, 0.04);
  p.rect(1.28, -0.05, 0.08, 0.14);
};

export const STORY = {
  top: ICONS.logo,
  panel: plan,
  stack: [build, review, monitor],
  core: next,
  brace: ICONS.branch,
  port: PLATES.ports([ICONS.play, stop, ICONS.check, pullRequest], 0.42),
  nodes: [pointer, ICONS.clock, ICONS.bolt],
  carts: [
    agent("CODEX"),
    agent("CLAUDE", "CODE"),
    agent("PI"),
  ],
  front,
  board: workflow,
  spacing: { y: [3.38, 2.87, 2.36, 1.85], gap: 0.62 },
  common: {
    top: ["Top plate", "Keeps a lid on things."],
    housing: ["Stream", "Holds one piece of work, start to finish."],
    clip: ["Context", "What one session learns, the next can use."],
    bottom: ["Base plate", "Keeps the bottom from falling out."],
    screws: ["M3 hex head screws · 8 mm", "Some parts are just screws."],
  },
  info: {
    panel: ["Plan", "Docs, issues and discussion, together."],
    stack0: ["Build", "Agents write the code."],
    stack1: ["Review", "Send it back, or send it on."],
    stack2: ["Monitor", "It shipped. Check that it worked."],
    core: ["Next step", "Every stream shows what to do next."],
    brace: ["Worktree", "Keeps each stream's changes separate."],
    port: ["Controls", "Start it, stop it, approve it, merge it."],
    cube0: ["By hand", "Start here. Automate when you're ready."],
    cube1: ["On a schedule", "Work starts when you said it would."],
    cube2: ["On an event", "Something happens. Work starts."],
    board: ["Workflow", "Tune your level of automation."],
    cart0: ["Codex", "Plug in the agents you already use."],
    cart1: ["Claude Code", "Switch agents. Keep the stream."],
    cart2: ["Pi", "Bring the models you want."],
  },
};
