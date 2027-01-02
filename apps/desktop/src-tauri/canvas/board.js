// The arithmetic of a sketch's board, apart from any page: which layer is
// under the pointer, where a dragged layer would nest, Frame selection, and
// the Tailwind classes the inspector reads and writes. sketches.js draws it.
(() => {
  const DEFAULT_SIZE = { frame: [240, 160], rect: [100, 100], ellipse: [100, 100], polygon: [100, 100], star: [100, 100], line: [100, 0] };
  // Drawn as SVG (the core writes what's inside): filled, or a stroke for a line.
  const SHAPES = new Set(["line", "polygon", "star"]);
  // The star's points in percent of its box, as the core draws it.
  const STAR = "50% 0, 61.23% 38.2%, 97.55% 38.2%, 68.17% 61.8%, 79.39% 100%, 50% 76.4%, 20.61% 100%, 31.83% 61.8%, 2.45% 38.2%, 38.77% 38.2%";
  const FILL = { frame: "#ffffff", rect: "#d9d9d9", ellipse: "#d9d9d9" };
  const round = (n) => Math.round(n);
  const px = (n) => `[${round(n)}px]`;
  const inside = (box, { x, y }) => x >= box.x && x <= box.x + box.w && y >= box.y && y <= box.y + box.h;

  /**
   * Every layer of the drafts, in paint order (a parent before its children,
   * siblings bottom first), with its parent, its draft, and its box from `boxes`.
   */
  function flatten(drafts, boxes) {
    const items = [];
    const walk = (node, parent, draft, depth) => {
      items.push({
        id: node.id,
        name: node.name,
        kind: node.kind,
        classes: node.classes ?? [],
        text: node.text ?? null,
        component: node.component ?? null,
        children: (node.children ?? []).map((child) => child.id),
        parent,
        draft,
        depth,
        box: boxes[node.id] ?? null,
      });
      // An instance is one layer: what's inside belongs to its component.
      if (node.kind === "instance") return;
      for (const child of node.children ?? []) walk(child, node.id, draft, depth + 1);
    };
    for (const draft of drafts) walk(draft.root, null, draft.id, 0);
    return items;
  }

  /** The topmost layer under `point`, or null. */
  function hitTest(items, point) {
    for (let at = items.length - 1; at >= 0; at -= 1) {
      const item = items[at];
      if (item.box && inside(item.box, point)) return item.id;
    }
    return null;
  }

  /**
   * What a click on `hit` (the layer in front under the pointer, the deepest) selects: one level
   * deeper each click, as design tools do. Outside the selection, the top-level layer it's in;
   * inside a selected layer, the next level down; beside a selected layer (a sibling's, or
   * inside one), the layer at that level. `deep` (⌘) goes straight to `hit`.
   */
  function clickTarget(items, hit, selected = [], deep = false) {
    if (!hit || deep) return hit;
    const byId = new Map(items.map((item) => [item.id, item]));
    const chain = [];
    for (let at = hit; at && !chain.includes(at); at = byId.get(at)?.parent ?? null) chain.unshift(at);
    let level = 0;
    for (const id of selected) {
      const index = chain.indexOf(id);
      if (index >= 0) {
        level = Math.max(level, Math.min(index + 1, chain.length - 1));
        continue;
      }
      const parent = byId.get(id)?.parent ?? null;
      if (parent === null) continue;
      const at = chain.indexOf(parent);
      if (at >= 0) level = Math.max(level, at + 1);
    }
    return chain[Math.min(level, chain.length - 1)];
  }

  /** Every layer inside these (themselves included). */
  function within(items, ids) {
    const all = new Set(ids);
    for (const item of items) if (item.parent && all.has(item.parent)) all.add(item.id);
    return all;
  }

  /**
   * Whether a right-click on `hit` (the deepest layer under the pointer, or null) is a right-click
   * on the selection: on the empty board or a gap, on a selected layer or something inside one, or
   * on a frame every selected layer sits in. Any other layer in front is what's right-clicked.
   */
  function keepsSelection(items, hit, selected) {
    if (!hit) return true;
    if (within(items, selected).has(hit)) return true;
    const byId = new Map(items.map((item) => [item.id, item]));
    const inHit = (id) => {
      const seen = new Set();
      for (let at = byId.get(id)?.parent ?? null; at && !seen.has(at); at = byId.get(at)?.parent ?? null) {
        if (at === hit) return true;
        seen.add(at);
      }
      return false;
    };
    const present = selected.filter((id) => byId.has(id));
    return present.length > 0 && present.every(inHit);
  }

  /** The deepest frame under `point` that isn't moving, or inside what is. */
  function nestTarget(items, point, moving) {
    const skip = within(items, moving);
    for (let at = items.length - 1; at >= 0; at -= 1) {
      const item = items[at];
      if (item.kind !== "frame" || skip.has(item.id) || !item.box) continue;
      if (inside(item.box, point)) return item.id;
    }
    return null;
  }

  /** Where a layer dropped at `point` goes among an auto-layout frame's children. */
  function insertionIndex(children, point, direction) {
    const along = direction === "column" ? "y" : "x";
    const size = direction === "column" ? "h" : "w";
    let index = 0;
    for (const box of children) {
      if (point[along] > box[along] + box[size] / 2) index += 1;
    }
    return index;
  }

  function selectionBounds(boxes) {
    const left = Math.min(...boxes.map((box) => box.x));
    const top = Math.min(...boxes.map((box) => box.y));
    const right = Math.max(...boxes.map((box) => box.x + box.w));
    const bottom = Math.max(...boxes.map((box) => box.y + box.h));
    return { x: round(left), y: round(top), w: round(right - left), h: round(bottom - top) };
  }

  /** One gesture: a new frame at the selection's bounds, and each item moved into it where it is. */
  function frameSelection(selected, name, { parent = null, index = null, at = null } = {}) {
    const bounds = selectionBounds(selected.map((item) => item.box));
    const classes = [`w-${px(bounds.w)}`, `h-${px(bounds.h)}`];
    return [
      // Layers in a frame get their new frame there, at `index`, offset `at` in it; others, on the board.
      parent
        ? { type: "insert", parent, index, kind: "frame", name, classes, text: null, x: round(at?.x ?? 0), y: round(at?.y ?? 0) }
        : { type: "create_draft", kind: "frame", name, x: bounds.x, y: bounds.y, classes, text: null },
      ...selected.map((item) => ({
        type: "move",
        node: item.id,
        parent: "$0",
        index: null,
        x: round(item.box.x - bounds.x),
        y: round(item.box.y - bounds.y),
      })),
    ];
  }

  /*
   * Framing never moves anything. In a Flex frame the new frame is Flex too, arranged as its
   * parent arranges (a snapshot, written as its own classes): direction, gaps, justify, align,
   * wrap. Not its looks or its size: no padding, fill, stroke, radius, effects or opacity, and it
   * hugs what it wraps, or fills on an axis where they fill.
   */
  const ARRANGES = (name) =>
    /^(flex|inline-flex|flex-(row|col)(-reverse)?|flex-(wrap|nowrap|wrap-reverse)|gap(-[xy])?-.+|justify-(start|end|center|between|around|evenly|stretch|normal)|items-.+|content-(start|end|center|between|around|evenly|stretch|normal|baseline))$/.test(name);
  /** Frame selection in a Flex frame: the ops, the new frame in the first one's slot, the layers in it in order. */
  function frameInFlex({ parent, chosen, name, boxes = {} }) {
    const style = readStyle(parent.classes);
    const direction = style.layout ?? "row";
    const parentItems = style.align ?? "stretch";
    let classes = parent.classes.filter(ARRANGES);
    const order = parent.children;
    const inOrder = [...chosen].sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    // Spread out (between, around, evenly): the room it had between them is the new frame's gap,
    // so the parent shares out what's left just as before, and nothing moves. (Only for layers
    // side by side in one line: ones apart, or wrapping, reflow anyway.)
    const spread = parent.classes.some((each) => /^justify-(between|around|evenly)$/.test(each));
    const together = inOrder.every((child, at) => at === 0 || order.indexOf(child.id) === order.indexOf(inOrder[at - 1].id) + 1);
    const wraps = parent.classes.some((each) => each === "flex-wrap" || each === "flex-wrap-reverse");
    const placed = inOrder.map((child) => boxes[child.id]).filter(Boolean);
    if (spread && together && !wraps && placed.length > 1 && placed.length === inOrder.length) {
      const across = direction !== "column";
      const [first, second] = [...placed].sort((a, b) => (across ? a.x - b.x : a.y - b.y));
      const room = round(across ? second.x - (first.x + first.w) : second.y - (first.y + first.h));
      const mainGap = across ? "gap-x-" : "gap-y-";
      const crossGap = across ? "gap-y-" : "gap-x-";
      const both = classes.find((each) => /^gap-(?!x-|y-)/.test(each));
      classes = classes.filter((each) => each !== both && !each.startsWith(mainGap));
      if (both && !classes.some((each) => each.startsWith(crossGap))) classes.push(both.replace(/^gap-/, crossGap));
      classes.push(`${mainGap}[${Math.max(0, room)}px]`);
    }
    for (const axis of ["width", "height"]) {
      // Fill where any of them fills (so they keep their room), hug otherwise.
      const fills = chosen.some((child) => sizeModes(child.classes, direction, parentItems)[axis] === "fill");
      const made = sizeModeClasses(classes, axis, fills ? "fill" : "hug", direction, parentItems);
      classes = classes.filter((each) => !made.remove.includes(each)).concat(made.add);
    }
    // Along the direction, it grows by as many shares as the layers it wraps did, so a layer
    // beside it that grows too keeps its share.
    const weight = inOrder.reduce((sum, child) => {
      const grows = child.classes.find((each) => each === "grow" || each === "flex-1" || /^grow-\[[\d.]+\]$/.test(each));
      return sum + (grows ? (Number.parseFloat(/\[([\d.]+)\]/.exec(grows)?.[1] ?? "1") || 0) : 0);
    }, 0);
    if (weight > 1 && classes.includes("grow")) classes = classes.map((each) => (each === "grow" ? `grow-[${round(weight)}]` : each));
    return [
      { type: "insert", parent: parent.id, index: order.indexOf(inOrder[0].id), kind: "frame", name, classes, text: null, x: 0, y: 0 },
      ...inOrder.map((child) => ({ type: "move", node: child.id, parent: "$0", index: null, x: 0, y: 0 })),
    ];
  }
  /**
   * Remove frame: its layers back where it was (its slot, in order) and the frame gone, as one
   * gesture. In a Flex frame they reflow; in a free one, and on the board, they stay where they are.
   */
  function unframeOps({ items, boxes, frame, flex }) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const it = byId(frame);
    if (!it) return [];
    const siblings = it.parent ? (byId(it.parent)?.children ?? []) : items.filter((item) => item.depth === 0).map((item) => item.id);
    const at = siblings.indexOf(frame);
    const room = it.parent ? (boxes[it.parent]?.inner ?? boxes[it.parent] ?? { x: 0, y: 0 }) : { x: 0, y: 0 };
    return [
      ...it.children.map((id, k) => {
        const box = boxes[id] ?? { x: 0, y: 0 };
        const place = flex ? { x: 0, y: 0 } : { x: round(box.x - room.x), y: round(box.y - room.y) };
        return { type: "move", node: id, parent: it.parent, index: at + k, ...place };
      }),
      { type: "delete", node: frame },
    ];
  }

  /** A box's offset in its frame, kept inside it as far as it fits. */
  /**
   * A box's offset in its frame, kept inside it as far as it fits. Offsets
   * and room are the frame's inside (`inner`, within its border), which is
   * what `left-[…]` and `top-[…]` measure from.
   */
  function clampInto(box, frame) {
    const room = frame.inner ?? frame;
    const keep = (at, length, space) => Math.max(0, Math.min(round(at), round(space - length)));
    return { x: keep(box.x - room.x, box.w, room.w), y: keep(box.y - room.y, box.h, room.h) };
  }

  /** The selected layers that aren't inside another selected one: moving a frame moves what's in it. */
  function outermost(items, ids) {
    const byId = new Map(items.map((item) => [item.id, item]));
    const chosen = new Set(ids);
    const inside = (id) => {
      for (let at = byId.get(id)?.parent; at; at = byId.get(at)?.parent) if (chosen.has(at)) return true;
      return false;
    };
    return ids.filter((id) => byId.has(id) && !inside(id)).filter((id, index, all) => all.indexOf(id) === index);
  }

  const isOutside = (point, frame) => !inside(frame, point);

  /**
   * The box drawn from `start` to `now`, or the kind's default size for a click. With `square`
   * (Shift), it's as wide as it's tall, the longer side winning, growing toward the pointer; a
   * line snaps to the nearest 45°.
   */
  function drawnBox(start, now, kind, square = false) {
    if (square) {
      let dx = now.x - start.x;
      let dy = now.y - start.y;
      const slant = Math.tan(Math.PI / 8);
      if (kind === "line" && Math.abs(dy) < Math.abs(dx) * slant) dy = 0;
      else if (kind === "line" && Math.abs(dx) < Math.abs(dy) * slant) dx = 0;
      else {
        const side = Math.max(Math.abs(dx), Math.abs(dy));
        dx = Math.sign(dx || 1) * side;
        dy = Math.sign(dy || 1) * side;
      }
      now = { x: start.x + dx, y: start.y + dy };
    }
    const w = Math.abs(now.x - start.x);
    const h = Math.abs(now.y - start.y);
    if (kind === "line") {
      // Corner to corner of what's dragged, however flat; flipped when it rises. A click: flat, the default length.
      if (w < 8 && h < 8) return { x: round(start.x), y: round(start.y), w: DEFAULT_SIZE.line[0], h: 0, rising: false };
      return { x: round(Math.min(start.x, now.x)), y: round(Math.min(start.y, now.y)), w: round(w), h: round(h), rising: (now.x - start.x) * (now.y - start.y) < 0 };
    }
    if (w < 8 || h < 8) {
      const [dw, dh] = DEFAULT_SIZE[kind] ?? [100, 100];
      return { x: round(start.x), y: round(start.y), w: dw, h: dh };
    }
    return { x: round(Math.min(start.x, now.x)), y: round(Math.min(start.y, now.y)), w: round(w), h: round(h) };
  }

  const toBoard = (view, { x, y }) => ({ x: (x - view.x) / view.zoom, y: (y - view.y) / view.zoom });
  const toScreen = (view, { x, y }) => ({ x: view.x + x * view.zoom, y: view.y + y * view.zoom });

  /* The inspector's classes. */
  const arbitrary = (classes, prefix, test = () => true) => {
    for (const name of classes) {
      if (!name.startsWith(`${prefix}[`) || !name.endsWith("]")) continue;
      const value = name.slice(prefix.length + 1, -1);
      if (test(value)) return { name, value };
    }
    return null;
  };
  const isColor = (value) => value.startsWith("#") || value.startsWith("rgb") || value.startsWith("color:");
  const pixels = (value) => (/^-?[\d.]+px$/.test(value) ? Number.parseFloat(value) : null);
  const numberOf = (found) => (found ? pixels(found.value) : null);
  const ALIGN = ["start", "center", "end", "stretch", "baseline"];
  const JUSTIFY = ["start", "center", "end", "between", "around", "evenly"];
  const TEXT_ALIGN = ["left", "center", "right", "justify"];

  /** What a layer's classes set, for the inspector's fields. */
  function readStyle(classes) {
    const has = (name) => classes.includes(name);
    const layout = has("flex") || has("inline-flex") ? (has("flex-col") ? "column" : "row") : null;
    const fill = arbitrary(classes, "bg-", isColor);
    const stroke = arbitrary(classes, "border-", isColor);
    const strokeWidth = arbitrary(classes, "border-", (value) => pixels(value) !== null);
    const radius = has("rounded-full") ? "full" : numberOf(arbitrary(classes, "rounded-"));
    const weight = arbitrary(classes, "font-", (value) => /^\d+$/.test(value));
    return {
      layout,
      gap: numberOf(arbitrary(classes, "gap-")),
      padding: numberOf(arbitrary(classes, "p-")),
      align: ALIGN.find((value) => has(`items-${value}`)) ?? null,
      justify: JUSTIFY.find((value) => has(`justify-${value}`)) ?? null,
      fill: fill?.value ?? null,
      stroke: stroke?.value ?? null,
      strokeWidth: strokeWidth ? pixels(strokeWidth.value) : has("border") ? 1 : null,
      radius,
      w: numberOf(arbitrary(classes, "w-")),
      h: numberOf(arbitrary(classes, "h-")),
      fontSize: numberOf(arbitrary(classes, "text-", (value) => pixels(value) !== null)),
      fontWeight: weight ? Number(weight.value) : null,
      color: arbitrary(classes, "text-", isColor)?.value ?? null,
      textAlign: TEXT_ALIGN.find((value) => has(`text-${value}`)) ?? null,
    };
  }

  /** The classes a new layer is drawn with. */
  function newClasses(kind, { w, h, rising = false }) {
    if (kind === "text") {
      const sized = w ? [`w-${px(w)}`] : [];
      return [...sized, "text-[16px]", "text-[#111111]", w ? "whitespace-pre-wrap" : "whitespace-pre"];
    }
    if (kind === "line") return [`w-${px(w)}`, `h-${px(h)}`, "[stroke:#000000]", "[stroke-width:2px]", ...(rising ? ["[scale:1_-1]"] : [])];
    if (SHAPES.has(kind)) return [`w-${px(w)}`, `h-${px(h)}`, "[fill:#d9d9d9]"];
    const classes = [`w-${px(w)}`, `h-${px(h)}`, `bg-[${FILL[kind] ?? "#d9d9d9"}]`];
    if (kind === "ellipse") classes.push("rounded-full");
    return classes;
  }


  /* The inspector writes CSS; a draft takes Tailwind classes. */
  /** A value as it goes in brackets: spaces as underscores, double quotes as single. */
  const bracket = (value) => String(value).trim().replace(/_/g, "\\_").replace(/"/g, "'").replace(/\s+/g, "_");
  /** A color, with no spaces after its commas: `rgb(255,0,0)`. */
  const compact = (value) => String(value).trim().replace(/,\s+/g, ",");
  const UTILITY = {
    width: "w", height: "h", "min-width": "min-w", "max-width": "max-w", "min-height": "min-h", "max-height": "max-h",
    left: "left", top: "top", right: "right", bottom: "bottom",
    padding: "p", "padding-top": "pt", "padding-right": "pr", "padding-bottom": "pb", "padding-left": "pl",
    margin: "m", "margin-top": "mt", "margin-right": "mr", "margin-bottom": "mb", "margin-left": "ml",
    gap: "gap", "row-gap": "gap-y", "column-gap": "gap-x",
    "border-radius": "rounded", "border-top-left-radius": "rounded-tl", "border-top-right-radius": "rounded-tr",
    "border-bottom-right-radius": "rounded-br", "border-bottom-left-radius": "rounded-bl",
    "line-height": "leading", "letter-spacing": "tracking", opacity: "opacity", "z-index": "z", order: "order", "flex-basis": "basis",
  };
  const SIZE_WORDS = { "fit-content": "fit", "100%": "full", auto: "auto", "max-content": "max", "min-content": "min" };
  const SIZED = new Set(["width", "height", "min-width", "max-width", "min-height", "max-height"]);
  const KEYWORDS = {
    display: { flex: "flex", "inline-flex": "inline-flex", grid: "grid", "inline-grid": "inline-grid", block: "block", "inline-block": "inline-block", inline: "inline", none: "hidden", contents: "contents", "flow-root": "flow-root", "list-item": "list-item", table: "table" },
    position: { static: "static", relative: "relative", absolute: "absolute", fixed: "fixed", sticky: "sticky" },
    "flex-direction": { row: "flex-row", column: "flex-col", "row-reverse": "flex-row-reverse", "column-reverse": "flex-col-reverse" },
    "flex-wrap": { wrap: "flex-wrap", nowrap: "flex-nowrap", "wrap-reverse": "flex-wrap-reverse" },
    "align-items": { "flex-start": "items-start", start: "items-start", "flex-end": "items-end", end: "items-end", center: "items-center", baseline: "items-baseline", stretch: "items-stretch", normal: "items-stretch" },
    "justify-content": { "flex-start": "justify-start", start: "justify-start", "flex-end": "justify-end", end: "justify-end", center: "justify-center", "space-between": "justify-between", "space-around": "justify-around", "space-evenly": "justify-evenly", stretch: "justify-stretch", normal: "justify-normal" },
    "align-self": { auto: "self-auto", "flex-start": "self-start", start: "self-start", "flex-end": "self-end", end: "self-end", center: "self-center", stretch: "self-stretch", baseline: "self-baseline" },
    "align-content": { "flex-start": "content-start", "flex-end": "content-end", center: "content-center", "space-between": "content-between", "space-around": "content-around", "space-evenly": "content-evenly", stretch: "content-stretch", normal: "content-normal" },
    "justify-items": { start: "justify-items-start", end: "justify-items-end", center: "justify-items-center", stretch: "justify-items-stretch" },
    "justify-self": { auto: "justify-self-auto", start: "justify-self-start", end: "justify-self-end", center: "justify-self-center", stretch: "justify-self-stretch" },
    "text-align": { left: "text-left", center: "text-center", right: "text-right", justify: "text-justify", start: "text-start", end: "text-end" },
    "border-style": { solid: "border-solid", dashed: "border-dashed", dotted: "border-dotted", double: "border-double", none: "border-none" },
    "font-style": { italic: "italic", normal: "not-italic" },
    "text-transform": { uppercase: "uppercase", lowercase: "lowercase", capitalize: "capitalize", none: "normal-case" },
    "box-sizing": { "border-box": "box-border", "content-box": "box-content" },
    "overflow-x": { visible: "overflow-x-visible", hidden: "overflow-x-hidden", clip: "overflow-x-clip", auto: "overflow-x-auto", scroll: "overflow-x-scroll" },
    "overflow-y": { visible: "overflow-y-visible", hidden: "overflow-y-hidden", clip: "overflow-y-clip", auto: "overflow-y-auto", scroll: "overflow-y-scroll" },
    "white-space": { normal: "whitespace-normal", nowrap: "whitespace-nowrap", pre: "whitespace-pre", "pre-wrap": "whitespace-pre-wrap", "pre-line": "whitespace-pre-line", "break-spaces": "whitespace-break-spaces" },
    "flex-grow": { 1: "grow", 0: "grow-0" },
    "flex-shrink": { 1: "shrink", 0: "shrink-0" },
  };
  const SIDE = { top: "t", right: "r", bottom: "b", left: "l" };
  const bracketed = (value) => `[${bracket(value)}]`;

  /** The class that sets `prop` to `value`. */
  function tailwindFor(prop, value) {
    const word = KEYWORDS[prop]?.[String(value).trim()];
    if (word) return word;
    if (SIZED.has(prop) && SIZE_WORDS[value]) return `${UTILITY[prop]}-${SIZE_WORDS[value]}`;
    if (UTILITY[prop]) return `${UTILITY[prop]}-${bracketed(value)}`;
    if (prop === "background-color") return `bg-${bracketed(compact(value))}`;
    if (prop === "color") return /^(#|rgb|hsl)/.test(value) ? `text-${bracketed(compact(value))}` : `text-[color:${bracket(compact(value))}]`;
    if (prop === "font-size") return /^[\d.]+(px|rem|em)$/.test(value) ? `text-${bracketed(value)}` : `text-[length:${bracket(value)}]`;
    if (prop === "font-weight") return `font-${bracketed(value)}`;
    if (prop === "font-family") return `font-${bracketed(value)}`;
    if (prop === "border-width") return `border-${bracketed(value)}`;
    if (prop === "border-color") return /^(#|rgb|hsl)/.test(value) ? `border-${bracketed(compact(value))}` : `border-[color:${bracket(compact(value))}]`;
    const side = /^border-(top|right|bottom|left)-(width|color)$/.exec(prop);
    if (side) return `border-${SIDE[side[1]]}-${side[2] === "color" && !/^(#|rgb|hsl)/.test(value) ? `[color:${bracket(compact(value))}]` : bracketed(side[2] === "color" ? compact(value) : value)}`;
    if (prop === "flex-grow") return `grow-${bracketed(value)}`;
    if (prop === "flex-shrink") return `shrink-${bracketed(value)}`;
    if (prop === "box-shadow") return `shadow-${bracketed(value)}`;
    // An SVG shape's colors, compact as the others are.
    if (prop === "fill" || prop === "stroke") return `[${prop}:${bracket(compact(value))}]`;
    return `[${prop}:${bracket(value)}]`;
  }

  const REVERSE = new Map();
  for (const [prop, words] of Object.entries(KEYWORDS)) for (const name of Object.values(words)) if (!REVERSE.has(name)) REVERSE.set(name, prop);
  const PREFIXES = Object.entries(UTILITY)
    .map(([prop, prefix]) => [`${prefix}-`, prop])
    .sort((a, b) => b[0].length - a[0].length);

  /** The CSS property a draft's class sets, or null. */
  function propOf(name) {
    const property = /^\[([a-z-]+):/.exec(name);
    if (property) return property[1];
    if (REVERSE.has(name)) return REVERSE.get(name);
    if (name === "flex-1") return "flex-grow";
    if (name === "rounded") return "border-radius";
    if (name === "border") return "border-width";
    if (name === "shadow" || name.startsWith("shadow-")) return "box-shadow";
    const value = (prefix) => (name.startsWith(prefix) ? name.slice(prefix.length) : null);
    const arbitrary = (rest) => (rest?.startsWith("[") ? rest.slice(1, -1) : null);
    let rest = value("text-");
    if (rest !== null) {
      const inside = arbitrary(rest);
      if (inside?.startsWith("length:") || /^[\d.]+(px|rem|em)$/.test(inside ?? "") || /^(xs|sm|base|lg|\d?xl)$/.test(rest)) return "font-size";
      return "color";
    }
    rest = value("font-");
    if (rest !== null) return /^(\[\d+\]|thin|extralight|light|normal|medium|semibold|bold|extrabold|black)$/.test(rest) ? "font-weight" : "font-family";
    rest = value("bg-");
    if (rest !== null) return rest.startsWith("[url") || rest.startsWith("gradient") ? "background-image" : "background-color";
    const sided = /^border-([trbl])-(.*)$/.exec(name);
    if (sided) {
      const sideName = Object.keys(SIDE).find((key) => SIDE[key] === sided[1]);
      const width = /^\d+$/.test(sided[2]) || /^\[[\d.]+px\]$/.test(sided[2]);
      return `border-${sideName}-${width ? "width" : "color"}`;
    }
    rest = value("border-");
    if (rest !== null) return /^\d+$/.test(rest) || /^\[[\d.]+px\]$/.test(rest) ? "border-width" : "border-color";
    if (name === "grow" || name.startsWith("grow-")) return "flex-grow";
    if (name === "shrink" || name.startsWith("shrink-")) return "flex-shrink";
    if (name.startsWith("rounded-")) {
      const corner = /^rounded-(tl|tr|br|bl)-/.exec(name);
      return corner ? { tl: "border-top-left-radius", tr: "border-top-right-radius", br: "border-bottom-right-radius", bl: "border-bottom-left-radius" }[corner[1]] : "border-radius";
    }
    for (const [prefix, prop] of PREFIXES) if (name.startsWith(prefix)) return prop;
    return null;
  }

  /**
   * One gesture of the inspector's CSS changes for a layer, as classes to add
   * and take out. `#text` is the layer's text and `@class` its whole class
   * list; other attributes (`@id`, `@href`…) aren't styles, and a draft takes
   * only classes and text, so they come back as unsupported.
   */
  function cssOps(classes, changes) {
    const add = [];
    const remove = [];
    const unsupported = [];
    let text = null;
    const drop = (name) => {
      if (!remove.includes(name)) remove.push(name);
    };
    for (const [prop, value] of Object.entries(changes)) {
      if (prop === "#text") {
        text = value ?? "";
        continue;
      }
      if (prop === "@class") {
        const next = String(value ?? "").split(/\s+/).filter(Boolean);
        for (const name of next) if (!classes.includes(name)) add.push(name);
        for (const name of classes) if (!next.includes(name)) drop(name);
        continue;
      }
      if (prop.startsWith("@")) {
        unsupported.push(prop.slice(1));
        continue;
      }
      const made = value === null || value === "" ? null : tailwindFor(prop, value);
      for (const name of classes) if (propOf(name) === prop && name !== made) drop(name);
      if (made && !classes.includes(made)) add.push(made);
    }
    // Every corner set apart: the one radius for all of them has nothing left to say.
    const CORNERS = ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];
    if (CORNERS.every((corner) => changes[corner])) for (const name of classes) if (propOf(name) === "border-radius" && !add.includes(name)) drop(name);
    return { add, remove, text, unsupported };
  }

  /* Sizing in an auto layout frame. */
  const SIZE_PREFIX = { width: "w-", height: "h-" };
  const sizeClass = (classes, axis) => classes.find((name) => name.startsWith(SIZE_PREFIX[axis]));
  const mainOf = (direction) => (String(direction).startsWith("column") || direction === "col" ? "height" : "width");
  const GROWS = (name) => name === "grow" || name === "flex-1" || /^grow-\[/.test(name) || name.startsWith("basis-");

  /** Fixed, Hug or Fill on each axis, for a layer in a frame going `direction`. */
  function sizeModes(classes, direction, parentItems = "stretch") {
    const main = mainOf(direction);
    const modes = {};
    for (const axis of ["width", "height"]) {
      const size = sizeClass(classes, axis);
      const along = axis === main;
      // `grow-[2]` is how the inspector writes a Grow it's given; a zero one doesn't grow.
      const grows = (name) => name === "grow" || name === "flex-1" || Number.parseFloat(/^grow-\[([\d.]+)\]$/.exec(name)?.[1] ?? "0") > 0;
      if (along && classes.some(grows)) modes[axis] = "fill";
      else if (size?.endsWith("-full")) modes[axis] = "fill";
      else if (!along && classes.includes("self-stretch") && !size) modes[axis] = "fill";
      else if (!along && !size && !classes.some((name) => name.startsWith("self-")) && parentItems === "stretch") modes[axis] = "fill";
      else if (size && /-\[[\d.]+px\]$/.test(size)) modes[axis] = "fixed";
      else modes[axis] = "hug";
    }
    return modes;
  }

  /** What makes `axis` `mode` in a frame going `direction`, from `classes`. */
  function sizeModeClasses(classes, axis, mode, direction, parentItems = "stretch") {
    const along = axis === mainOf(direction);
    const size = sizeClass(classes, axis);
    const add = [];
    const remove = [];
    if (mode === "fill") {
      if (along) {
        if (!classes.some((name) => name === "grow" || name === "flex-1")) add.push("grow");
        if (size && !size.endsWith("-full")) remove.push(size);
      } else if (!size?.endsWith("-full")) {
        if (!classes.includes("self-stretch")) add.push("self-stretch");
        if (size) remove.push(size);
      }
    } else {
      if (along) remove.push(...classes.filter(GROWS));
      else if (classes.includes("self-stretch")) remove.push("self-stretch");
      if (mode === "hug") {
        const implicit = !size && (along || parentItems !== "stretch" || classes.some((name) => name.startsWith("self-") && name !== "self-stretch"));
        if (!implicit && size !== `${SIZE_PREFIX[axis]}fit`) add.push(`${SIZE_PREFIX[axis]}fit`);
        if (size && size !== `${SIZE_PREFIX[axis]}fit`) remove.push(size);
      }
    }
    return { add, remove };
  }

  /** When a frame's direction changes, the classes that keep a layer's sizing as it was. */
  function syncSizeModes(classes, from, to, parentItems = "stretch") {
    const modes = sizeModes(classes, from, parentItems);
    let now = [...classes];
    const add = [];
    const remove = [];
    for (const axis of ["width", "height"]) {
      const change = sizeModeClasses(now, axis, modes[axis], to, parentItems);
      for (const name of change.remove) {
        now = now.filter((each) => each !== name);
        if (add.includes(name)) add.splice(add.indexOf(name), 1);
        else if (!remove.includes(name)) remove.push(name);
      }
      for (const name of change.add) {
        now.push(name);
        if (remove.includes(name)) remove.splice(remove.indexOf(name), 1);
        else if (!add.includes(name)) add.push(name);
      }
    }
    return { add, remove };
  }

  /* Copy, paste and duplicate. */
  /**
   * Where copied layers go, as one gesture's paste ops. A selected frame takes
   * them (never one of the copies itself): at the end of an auto layout frame,
   * at their place in a free one. Otherwise each goes next to its original:
   * a little down and right in a free frame or on the board, right after it
   * in auto layout. A layer from another sketch lands in the middle of the view.
   */
  /**
   * What a layer is, apart from its ids and names: its kind, classes and text, and what's in it,
   * the same way down. A copy of a layer is the same thing as the layer it was copied from.
   * The layer's own place in a free frame (`absolute left-[…] top-[…]`) isn't part of it, so a
   * nudged copy still matches; what's inside keeps its places.
   */
  function treeShape(items, id) {
    const byId = (each) => items.find((item) => item.id === each) ?? null;
    const placement = (name) => name === "absolute" || /^!?-?(left|top)-/.test(name);
    const shape = (each, root = false) => {
      const item = byId(each);
      if (!item) return null;
      const classes = root ? item.classes.filter((name) => !placement(name)) : [...item.classes];
      return [item.kind, item.component ?? "", classes.sort().join(" "), item.text ?? "", item.children.map((child) => shape(child))];
    };
    return JSON.stringify(shape(id, true));
  }

  /**
   * Where each copied layer goes: paste ops. A selection of the same thing as what's pasted
   * (what was copied, a copy of it, or a layer just like it) gets each copy beside it, just in
   * front, in its parent: so ⌘V, ⌘V, ⌘V stacks copies. Another frame selected gets them inside
   * it, as `into` (Paste into) always does. With neither, each goes beside its original, or in
   * the middle of the view when that isn't on this board.
   */
  function pastePlan({ layers, selected, items, boxes, sketchId, center, duplicate = false, nudge = 16, into: inside = false }) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const order = items.map((item) => item.id);
    const chosen = selected.map(byId).filter(Boolean).sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    const isOriginal = (layer, item) => layer.sketch === sketchId && layer.node === item.id;
    const alike = (layer, item) => isOriginal(layer, item) || (Boolean(layer.shape) && layer.shape === treeShape(items, item.id));
    // The selection matched to what's pasted, one for one: each copy goes beside its match.
    let anchors = null;
    if (!inside && chosen.length === layers.length) {
      const left = [...chosen];
      anchors = layers.map((layer) => {
        const found = left.find((item) => alike(layer, item));
        if (found) left.splice(left.indexOf(found), 1);
        return found ?? null;
      });
      if (anchors.some((each) => !each)) anchors = null;
    }
    const one = chosen.length === 1 ? chosen[0] : null;
    const into = !duplicate && one?.kind === "frame" && (inside || !anchors) ? one : null;
    // [parent, index] of each paste so far, as its index among the original children: each
    // earlier one at or before a slot moves it on by one.
    const shifted = [];
    const at = (parent, index) => {
      const key = parent ?? "";
      const moved = index + shifted.filter(([where, earlier]) => where === key && earlier <= index).length;
      shifted.push([key, index]);
      return moved;
    };
    const topLevel = items.filter((item) => item.depth === 0).map((item) => item.id);
    return layers.map((layer, count) => {
      const paste = (parent, index, x, y) => ({ type: "paste", parent, index, x: round(x), y: round(y), source: layer.jsx });
      if (into) {
        if (readStyle(into.classes).layout) return paste(into.id, at(into.id, into.children.length), 0, 0);
        const offset = layer.offset ?? { x: nudge, y: nudge };
        return paste(into.id, null, offset.x, offset.y);
      }
      const anchor = anchors?.[count] ?? (layer.sketch === sketchId ? byId(layer.node) : null);
      if (!anchor) {
        const box = layer.box ?? { w: 0, h: 0 };
        return paste(null, null, center.x - box.w / 2 + count * nudge, center.y - box.h / 2 + count * nudge);
      }
      const parent = anchor.parent ? byId(anchor.parent) : null;
      // Just in front of it: right after it in its parent's list (a Flex frame's next slot).
      const next = at(parent?.id ?? null, (parent ? parent.children : topLevel).indexOf(anchor.id) + 1);
      if (parent && readStyle(parent.classes).layout) return paste(parent.id, next, 0, 0);
      const box = boxes[anchor.id] ?? (anchor.id === layer.node ? layer.box : null) ?? { x: 0, y: 0 };
      if (!parent) return paste(null, next, box.x + nudge, box.y + nudge);
      const parentBox = boxes[parent.id] ?? { x: 0, y: 0 };
      const offset = (anchor.id === layer.node ? layer.offset : null) ?? { x: box.x - parentBox.x, y: box.y - parentBox.y };
      return paste(parent.id, next, offset.x + nudge, offset.y + nudge);
    });
  }

  /**
   * The insertion slot, kept until the pointer is `slack` past the middle of
   * the layer it crosses, so it doesn't flick between two slots at the line.
   */
  function stableIndex(children, point, direction, previous, slack) {
    const next = insertionIndex(children, point, direction);
    if (previous === null || previous === undefined || next === previous) return next;
    const along = direction === "column" ? "y" : "x";
    const size = direction === "column" ? "h" : "w";
    const middle = (box) => box[along] + box[size] / 2;
    if (next > previous) return point[along] > middle(children[next - 1]) + slack ? next : previous;
    return point[along] < middle(children[next]) - slack ? next : previous;
  }

  /** The icon a layer gets in Layers: its kind, and for an auto layout frame its direction. */
  function layerIcon({ kind, layout = null }) {
    if (kind === "frame") return layout === "row" ? "frame-row" : layout === "column" ? "frame-column" : "frame";
    return { rect: "rect", ellipse: "ellipse", text: "text", instance: "component", line: "line", polygon: "polygon", star: "star" }[kind] ?? "frame";
  }

  /* Motion: what slides where while a layer is dragged through an auto layout frame. */
  /**
   * Lays out an auto layout frame's layers with the dragged one at `slot`
   * (or, with no dragged layer, without the one that left), from `start`
   * along the frame: how far each other layer moves, and where the dragged
   * one lands. Across the frame, the dragged layer keeps its own place, or
   * `start`'s when it comes from elsewhere.
   */
  function gapShifts({ siblings, dragged, slot, direction, gap = 0, start = null }) {
    const along = direction === "column" ? "y" : "x";
    const size = direction === "column" ? "h" : "w";
    const across = along === "x" ? "y" : "x";
    const all = [...siblings, ...(dragged ? [dragged] : [])];
    const first = start ? start[along] : Math.min(...all.map((each) => each.box[along]));
    const order = [...siblings];
    if (dragged) order.splice(Math.max(0, Math.min(slot ?? order.length, order.length)), 0, dragged);
    const shifts = {};
    let dest = null;
    let at = first;
    for (const each of order) {
      if (each === dragged) dest = { [along]: round(at), [across]: round(start ? start[across] : dragged.box[across]) };
      else {
        const moved = round(at - each.box[along]);
        shifts[each.id] = along === "x" ? [moved, 0] : [0, moved];
      }
      at += each.box[size] + gap;
    }
    return { shifts, dest: dest && { x: dest.x, y: dest.y } };
  }

  /**
   * Snaps a box being moved in a free frame (or on the board): an edge or
   * its middle to a sibling's, or to the frame's, within `threshold`. Says
   * which lines to draw and how far the nearest siblings are.
   */
  function snap({ box, others, parent = null, threshold }) {
    const lines = (each) => ({ x: [each.x, each.x + each.w / 2, each.x + each.w], y: [each.y, each.y + each.h / 2, each.y + each.h] });
    const targets = [...others.map((each) => ({ box: each, sibling: true })), ...(parent ? [{ box: parent, sibling: false }] : [])];
    const moved = { ...box };
    const guides = [];
    for (const axis of ["x", "y"]) {
      let best = null;
      for (const [index, mine] of lines(box)[axis].entries()) {
        for (const target of targets) {
          for (const theirs of lines(target.box)[axis]) {
            const off = theirs - mine;
            if (Math.abs(off) > threshold) continue;
            // Closest wins; a sibling before the frame on a tie.
            if (!best || Math.abs(off) < Math.abs(best.off) - 1e-9 || (Math.abs(off - best.off) < 1e-9 && target.sibling && !best.sibling)) {
              best = { off, at: theirs, index, sibling: target.sibling };
            }
          }
        }
      }
      if (!best) continue;
      moved[axis] = box[axis] + best.off;
      const other = axis === "x" ? "y" : "x";
      const length = axis === "x" ? "h" : "w";
      const lined = targets.filter((target) => target.sibling === best.sibling && lines(target.box)[axis].some((line) => Math.abs(line - best.at) < 1e-6));
      const span = [moved, ...lined.map((target) => target.box)];
      guides.push({
        axis,
        at: round(best.at),
        from: round(Math.min(...span.map((each) => each[other]))),
        to: round(Math.max(...span.map((each) => each[other] + each[length]))),
      });
    }
    // How far the nearest sibling is on each side it overlaps.
    const gaps = [];
    for (const axis of ["x", "y"]) {
      const other = axis === "x" ? "y" : "x";
      const size = axis === "x" ? "w" : "h";
      const cross = axis === "x" ? "h" : "w";
      const facing = others.filter((each) => each[other] < moved[other] + moved[cross] && each[other] + each[cross] > moved[other]);
      const middle = (each) => (Math.max(each[other], moved[other]) + Math.min(each[other] + each[cross], moved[other] + moved[cross])) / 2;
      const after = facing.filter((each) => each[axis] >= moved[axis] + moved[size]).sort((a, b) => a[axis] - b[axis])[0];
      const before = facing.filter((each) => each[axis] + each[size] <= moved[axis]).sort((a, b) => b[axis] + b[size] - (a[axis] + a[size]))[0];
      if (after) gaps.push({ axis, from: round(moved[axis] + moved[size]), to: round(after[axis]), at: round(middle(after)), label: String(round(after[axis] - moved[axis] - moved[size])) });
      if (before) gaps.push({ axis, from: round(before[axis] + before[size]), to: round(moved[axis]), at: round(middle(before)), label: String(round(moved[axis] - before[axis] - before[size])) });
    }
    return { x: round(moved.x), y: round(moved.y), guides, gaps };
  }

  /* The arrow keys. */
  const ARROWS = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
  /** How far an arrow key moves a layer in a free frame or on the board: 1px, or 10px with Shift. */
  function nudge({ key, shiftKey }) {
    const way = ARROWS[key];
    if (!way) return null;
    const step = shiftKey ? 10 : 1;
    return { dx: way[0] * step, dy: way[1] * step };
  }
  /** The slot an arrow along an auto layout frame moves a layer to, as a move's index; null if it can't. */
  function nudgeSlot(order, id, key, direction) {
    const way = ARROWS[key];
    if (!way) return null;
    const step = direction === "column" ? way[1] : way[0];
    if (!step) return null;
    const at = order.indexOf(id);
    const next = at + step;
    if (at < 0 || next < 0 || next >= order.length) return null;
    return next;
  }

  /* The board frame. */
  /**
   * How big the board frame has to be: what the page last said, or more when
   * a layer being moved or resized reaches past it, so nothing is cut off
   * before the page renders and says so itself.
   */
  function boardFrameSize({ reported, origin, boxes, margin }) {
    let w = reported.w;
    let h = reported.h;
    for (const box of boxes) {
      if (!box) continue;
      w = Math.max(w, Math.ceil(box.x + box.w - origin.x + margin));
      h = Math.max(h, Math.ceil(box.y + box.h - origin.y + margin));
    }
    return { w, h };
  }
  /** Dots that show on the board's color: dark on a light one, light on a dark one. */
  function dotColor(color) {
    if (!color) return null;
    const hex = /^#([\da-f]{6}|[\da-f]{3})/i.exec(color.trim());
    let parts;
    if (hex) {
      const digits = hex[1].length === 3 ? [...hex[1]].map((digit) => digit + digit) : hex[1].match(/../g);
      parts = digits.map((pair) => Number.parseInt(pair, 16));
    } else parts = (color.match(/[\d.]+/g) ?? ["255", "255", "255"]).slice(0, 3).map(Number);
    const [red, green, blue] = parts.map((part) => {
      const channel = part / 255;
      return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    const light = 0.2126 * red + 0.7152 * green + 0.0722 * blue > 0.4;
    return light ? "rgb(0 0 0 / 0.16)" : "rgb(255 255 255 / 0.16)";
  }

  /* Several layers. */
  /** The layers on the board itself a marquee touches. */
  function marqueeHits(items, rect) {
    const touches = (box) => box && box.x < rect.x + rect.w && box.x + box.w > rect.x && box.y < rect.y + rect.h && box.y + box.h > rect.y;
    return items.filter((item) => item.depth === 0 && touches(item.box)).map((item) => item.id);
  }
  /**
   * Bring forward or send backward: each layer one place among the layers
   * beside it, as `{ node, parent, index }` for a move op (index among the
   * others, the first at the back). Several go together, the one furthest that
   * way first; one at the end, or against another selected, stays.
   */
  function restack(items, ids, way) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const orders = new Map();
    const orderOf = (parent) => {
      const key = parent ?? "";
      if (!orders.has(key)) orders.set(key, parent ? [...(byId(parent)?.children ?? [])] : items.filter((item) => item.depth === 0).map((item) => item.id));
      return orders.get(key);
    };
    const chosen = ids.map(byId).filter(Boolean);
    const place = (item) => orderOf(item.parent).indexOf(item.id);
    chosen.sort((a, b) => (way === "forward" ? place(b) - place(a) : place(a) - place(b)));
    const ops = [];
    for (const item of chosen) {
      const order = orderOf(item.parent);
      const from = order.indexOf(item.id);
      const to = way === "forward" ? from + 1 : from - 1;
      if (to < 0 || to >= order.length || chosen.some((other) => other.id === order[to])) continue;
      order.splice(from, 1);
      order.splice(to, 0, item.id);
      ops.push({ node: item.id, parent: item.parent, index: to });
    }
    return ops;
  }

  /** A layer's stroke, from its classes: its width, or null with none. An SVG shape's is its SVG stroke. */
  function strokeOf({ kind, classes }) {
    if (SHAPES.has(kind)) {
      const color = classes.find((name) => name.startsWith("[stroke:"));
      if (!color || color === "[stroke:none]") return null;
      const width = /^\[stroke-width:([\d.]+)px\]$/.exec(classes.find((name) => name.startsWith("[stroke-width:")) ?? "");
      return { width: width ? Number(width[1]) : 1 };
    }
    const width = readStyle(classes).strokeWidth;
    return width ? { width } : null;
  }
  /**
   * A stroke edited on several layers, for one that has none: the rest of a stroke, as design
   * tools give it. The selection's width (1px when theirs differ), a solid line, and black for
   * the color when it isn't what was edited. Nothing for a layer with a stroke, or another edit.
   */
  function strokeFill(layer, changes, selection) {
    const svg = SHAPES.has(layer.kind);
    const names = Object.keys(changes);
    const has = (part) =>
      names.some((name) => (svg ? name === (part === "color" ? "stroke" : `stroke-${part}`) : new RegExp(`^border(-(top|right|bottom|left))?-${part}$`).test(name)));
    if (!(has("color") || has("width") || (!svg && has("style"))) || strokeOf(layer)) return {};
    const widths = new Set(selection.map(strokeOf).filter(Boolean).map((each) => each.width));
    const width = `${widths.size === 1 ? [...widths][0] : 1}px`;
    const added = {};
    if (svg) {
      if (!has("color")) added.stroke = "#000000";
      if (!has("width")) added["stroke-width"] = width;
      return added;
    }
    if (!has("style")) added["border-style"] = "solid";
    if (!has("width")) added["border-width"] = width;
    if (!has("color")) added["border-color"] = "#000000";
    return added;
  }

  /** A box's size as the badge under a selection shows it: "81 × 81". */
  const sizeLabel = ({ w, h }) => `${round(w)} × ${round(h)}`;

  /** Each box stretched with the box around them all, from `from` to `to`. */
  function scaleBoxes(list, from, to) {
    const sx = from.w ? to.w / from.w : 1;
    const sy = from.h ? to.h / from.h : 1;
    return list.map((box) => ({
      x: round(to.x + (box.x - from.x) * sx),
      y: round(to.y + (box.y - from.y) * sy),
      w: round(box.w * sx),
      h: round(box.h * sy),
    }));
  }

  /**
   * Where a layer dropped on a row in Layers goes: `{ parent, index }` for a
   * move op, or null when it can't go there or wouldn't change. Rows list the
   * top of the stack first, so "above" a row is after it in code. `zone` is
   * "above", "below" or "into" (a frame, at the top). `open`: the row's frame
   * shows its layers under it, so just below it is inside, at the top. `out`:
   * levels to step out of below a frame's bottom layer (pulled left).
   */
  function layerDrop(items, moving, targetId, zone, { open = false, out = 0 } = {}) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const moved = byId(moving);
    let target = byId(targetId);
    if (!moved || !target) return null;
    const siblingsOf = (parent) =>
      (parent ? (byId(parent)?.children ?? []) : items.filter((item) => item.depth === 0).map((item) => item.id)).filter((id) => id !== moving);
    // Stepping out of a frame lands just in front of it (above it in Layers).
    let stepped = false;
    if (target.id === moving) {
      // Its own row, pulled left, as its frame's bottom layer: out a level, in front of the frame.
      if (zone !== "below" || out < 1 || !moved.parent || byId(moved.parent).children[0] !== moving) return null;
      target = byId(moved.parent);
      out -= 1;
      open = false;
      stepped = true;
    } else if (within(items, [moving]).has(target.id)) return null;
    let place;
    if (zone === "into" || (zone === "below" && open && target.kind === "frame" && siblingsOf(target.id).length)) {
      if (target.kind !== "frame") return null;
      place = { parent: target.id, index: siblingsOf(target.id).length };
    } else {
      // Below a frame's bottom layer, pulled left: out of the frame, just in front of it.
      for (let step = out; zone === "below" && step > 0 && target.parent && siblingsOf(target.parent)[0] === target.id; step -= 1) {
        target = byId(target.parent);
        stepped = true;
      }
      const siblings = siblingsOf(target.parent);
      place = { parent: target.parent, index: siblings.indexOf(target.id) + (zone === "above" || stepped ? 1 : 0) };
    }
    // Where it is now, among the same others: no change.
    const all = moved.parent ? byId(moved.parent).children : items.filter((item) => item.depth === 0).map((item) => item.id);
    if (place.parent === moved.parent && place.index === all.indexOf(moving)) return null;
    return place;
  }

  /**
   * Where a layer taken out of its frame for `parent` (a frame it's in, or the board with null)
   * goes among that parent's layers: just in front of the frame it came out of at that level,
   * as a move op's index. Null when `parent` isn't one it's leaving for.
   */
  function aboveFrame(items, id, parent) {
    const byId = (each) => items.find((item) => item.id === each) ?? null;
    const item = byId(id);
    if (!item?.parent || item.parent === parent) return null;
    let frame = byId(item.parent);
    while (frame && frame.parent !== parent) frame = frame.parent ? byId(frame.parent) : null;
    if (!frame) return null;
    const siblings = (parent ? (byId(parent)?.children ?? []) : items.filter((each) => each.depth === 0).map((each) => each.id)).filter((each) => each !== id);
    return siblings.indexOf(frame.id) + 1;
  }

  /**
   * Several layers dropped on a row in Layers, as one stack: `{ parent, index, moving, ops }`,
   * with `moving` in paint order (the back one first) and a move (`{ node, parent, index }`,
   * each index among the others then) for each, so they land together in that order. Null when
   * they can't go there or wouldn't change. One layer goes as layerDrop says.
   */
  function layerDropMany(items, moving, targetId, zone, options = {}) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const order = items.map((item) => item.id);
    const chosen = [...new Set(moving)].map(byId).filter(Boolean).sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    if (!chosen.length) return null;
    const ids = chosen.map((item) => item.id);
    const topLevel = () => items.filter((item) => item.depth === 0).map((item) => item.id);
    const childrenOf = (parent) => (parent ? [...(byId(parent)?.children ?? [])] : topLevel());
    let place;
    if (chosen.length === 1) place = layerDrop(items, ids[0], targetId, zone, options);
    else {
      const target = byId(targetId);
      if (!target || within(items, ids).has(target.id)) return null;
      const siblingsOf = (parent) => childrenOf(parent).filter((id) => !ids.includes(id));
      let at = target;
      if (zone === "into" || (zone === "below" && options.open && at.kind === "frame" && siblingsOf(at.id).length)) {
        if (at.kind !== "frame") return null;
        place = { parent: at.id, index: siblingsOf(at.id).length };
      } else {
        let stepped = false;
        for (let step = options.out ?? 0; zone === "below" && step > 0 && at.parent && siblingsOf(at.parent)[0] === at.id; step -= 1) {
          at = byId(at.parent);
          stepped = true;
        }
        place = { parent: at.parent, index: siblingsOf(at.parent).indexOf(at.id) + (zone === "above" || stepped ? 1 : 0) };
      }
      // Already together there, in this order: nothing.
      const final = siblingsOf(place.parent);
      final.splice(place.index, 0, ...ids);
      if (childrenOf(place.parent).join() === final.join()) return null;
    }
    if (!place) return null;
    // Each in turn, the back one first, just in front of the one before it (or of what's behind the stack).
    const current = new Map();
    const listOf = (parent) => {
      const key = parent ?? "";
      if (!current.has(key)) current.set(key, childrenOf(parent));
      return current.get(key);
    };
    const behind = childrenOf(place.parent).filter((id) => !ids.includes(id))[place.index - 1] ?? null;
    const ops = [];
    let previous = behind;
    for (const item of chosen) {
      const from = listOf(item.parent);
      if (from.includes(item.id)) from.splice(from.indexOf(item.id), 1);
      const into = listOf(place.parent);
      const index = previous === null ? 0 : into.indexOf(previous) + 1;
      into.splice(index, 0, item.id);
      ops.push({ node: item.id, parent: place.parent, index });
      previous = item.id;
    }
    return { parent: place.parent, index: place.index, moving: ids, ops };
  }

  /* Dragging rows in Layers. `rows` are the rows on screen, `{ node, at, depth, open, indent }`:
     `at` a row's place in the list, `indent` where its name starts, in px from the list's left. */
  const closedUp = (row, draggedAts) => row.at - draggedAts.filter((at) => at < row.at).length;
  const draggedPlaces = (rows, dragged) => rows.filter((row) => dragged.has(row.node)).map((row) => row.at);
  /** How many rows each row moves: up behind the dragged ones, and down past the gap at `gap`. */
  function rowOffsets(rows, dragged, gap) {
    const ats = draggedPlaces(rows, dragged);
    const offsets = {};
    for (const row of rows) {
      if (dragged.has(row.node)) continue;
      const place = closedUp(row, ats);
      offsets[row.node] = place + (place >= gap ? 1 : 0) - row.at;
    }
    return offsets;
  }
  /** Where a drop's gap goes in the list without the dragged rows, and how deep. */
  function gapFor(rows, items, dragged, drop) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const ats = draggedPlaces(rows, dragged);
    const siblings = (drop.parent ? (byId(drop.parent)?.children ?? []) : items.filter((item) => item.depth === 0).map((item) => item.id)).filter(
      (id) => !drop.moving.includes(id),
    );
    // Listed above it: the one in front of where it goes, and everything in that one.
    const front = siblings[drop.index];
    let at = null;
    if (front !== undefined) {
      const inside = within(items, [front]);
      const ends = rows.filter((row) => inside.has(row.node) && !dragged.has(row.node)).map((row) => closedUp(row, ats));
      if (ends.length) at = Math.max(...ends) + 1;
    } else if (drop.parent) {
      const row = rows.find((each) => each.node === drop.parent);
      if (row) at = closedUp(row, ats) + 1;
    } else at = 0;
    return at === null ? null : { at, depth: drop.parent ? (byId(drop.parent)?.depth ?? 0) + 1 : 0 };
  }
  /**
   * Where layers dragged in Layers land with the pointer `y` rows down the list and `x` px from
   * its left, the gap now at `gap`: a drop with its `gap`, "same" over the gap itself with
   * nothing to change, or null. Over the gap, pulling left steps out of a frame and pulling
   * right under a frame goes into it.
   */
  function rowDropAt({ rows, items, moving, dragged, gap, y, x, step }) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const ats = draggedPlaces(rows, dragged);
    const shown = (row) => {
      const place = closedUp(row, ats);
      return place + (gap && place >= gap.at ? 1 : 0);
    };
    const slot = Math.floor(y);
    const land = (target, zone, options) => {
      const drop = layerDropMany(items, moving, target.node, zone, options);
      if (!drop) return null;
      const where = gapFor(rows, items, dragged, drop);
      return where ? { ...drop, gap: where, target: target.node, zone } : null;
    };
    if (gap && slot === gap.at) {
      const before = rows.find((row) => !dragged.has(row.node) && shown(row) === slot - 1);
      if (!before) return "same";
      const item = byId(before.node);
      let drop = null;
      if (x >= before.indent + step && item?.kind === "frame") drop = land(before, "into", {});
      else if (x < before.indent) drop = land(before, "below", { open: before.open, out: 1 + Math.floor((before.indent - x) / step) });
      if (!drop || (drop.gap.at === gap.at && drop.gap.depth === gap.depth)) return "same";
      return drop;
    }
    const row = rows.find((each) => !dragged.has(each.node) && shown(each) === slot);
    if (!row) return null;
    const item = byId(row.node);
    const down = y - slot;
    const frame = item?.kind === "frame";
    const zone = frame ? (down < 0.25 ? "above" : down > 0.75 ? "below" : "into") : down < 0.5 ? "above" : "below";
    const out = x < row.indent ? 1 + Math.floor((row.indent - x) / step) : 0;
    return land(row, zone, { open: row.open, out });
  }

  /**
   * The box after dragging its `side` handle by `dx`, `dy`, the opposite side
   * staying put. `keepRatio` (Shift) keeps its shape: from a corner it follows
   * whichever side was pulled furthest; from a side, the other way grows about
   * its middle.
   */
  function resizedBox(from, side, dx, dy, keepRatio = false) {
    const box = { ...from };
    if (side.includes("e")) box.w = Math.max(1, from.w + dx);
    if (side.includes("w")) box.w = Math.max(1, from.w - dx);
    if (side.includes("s")) box.h = Math.max(1, from.h + dy);
    if (side.includes("n")) box.h = Math.max(1, from.h - dy);
    const across = side.includes("e") || side.includes("w");
    const down = side.includes("n") || side.includes("s");
    if (keepRatio && from.w > 0 && from.h > 0) {
      const sx = box.w / from.w;
      const sy = box.h / from.h;
      const scale = !down ? sx : !across ? sy : Math.abs(sx - 1) >= Math.abs(sy - 1) ? sx : sy;
      box.w = Math.max(1, from.w * scale);
      box.h = Math.max(1, from.h * scale);
      if (!across) box.x = from.x + (from.w - box.w) / 2;
      if (!down) box.y = from.y + (from.h - box.h) / 2;
    }
    if (side.includes("w")) box.x = from.x + from.w - box.w;
    if (side.includes("n")) box.y = from.y + from.h - box.h;
    return box;
  }

  /**
   * A frame leaving auto layout: each of its layers placed where it is now,
   * offset from inside the frame's border, and the frame made their anchor.
   */
  function outOfFlow({ frame, children, frameBox }) {
    const ops = [];
    if (!frame.classes.some((name) => ["relative", "absolute", "fixed", "sticky"].includes(name))) {
      ops.push({ type: "set_classes", node: frame.id, add: ["relative"], remove: [] });
    }
    const room = frameBox.inner ?? frameBox;
    for (const { id, box } of children) {
      if (!box) continue;
      ops.push({ type: "set_classes", node: id, add: ["absolute", `left-[${round(box.x - room.x)}px]`, `top-[${round(box.y - room.y)}px]`], remove: [] });
    }
    return ops;
  }

  /**
   * Inline CSS for a layer shown before the dev server renders it, from the
   * classes it's drawn with: what they'll do once the page has them. Size and
   * place come from its box.
   */
  function standInStyle(classes, kind = null) {
    const css = {};
    // A shape's stand-in is a box cut to its outline, until the real SVG renders.
    if (kind === "polygon" || kind === "star") {
      const fill = /^\[fill:(.*)\]$/.exec(classes.find((name) => name.startsWith("[fill:")) ?? "")?.[1] ?? "#d9d9d9";
      return { "background-color": fill, "clip-path": `polygon(${kind === "star" ? STAR : "50% 0, 100% 100%, 0 100%"})` };
    }
    if (kind === "line") {
      const stroke = /^\[stroke:(.*)\]$/.exec(classes.find((name) => name.startsWith("[stroke:")) ?? "")?.[1] ?? "#000000";
      const rising = classes.includes("[scale:1_-1]");
      return { "min-height": "2px", background: `linear-gradient(to ${rising ? "bottom" : "top"} right, transparent calc(50% - 1px), ${stroke} 50%, transparent calc(50% + 1px))` };
    }
    for (const name of classes) {
      const prop = propOf(name);
      const inside = /\[(.*)\]$/.exec(name)?.[1]?.replace(/_/g, " ").replace(/^(length|color):/, "");
      if (name === "rounded-full") css["border-radius"] = "9999px";
      else if (prop === "border-radius" && inside) css["border-radius"] = inside;
      else if (prop === "background-color" && inside) css["background-color"] = inside;
      else if (prop === "color" && inside) css.color = inside;
      else if (prop === "font-size" && inside) css["font-size"] = inside;
      else if (prop === "font-weight" && inside) css["font-weight"] = inside;
      else if (prop === "white-space") css["white-space"] = name.slice("whitespace-".length);
      else if (prop === "border-width" && inside) {
        css["border-width"] = inside;
        css["border-style"] = "solid";
      } else if (prop === "border-color" && inside) css["border-color"] = inside;
    }
    return css;
  }

  globalThis.sketchBoard = {
    flatten,
    hitTest,
    clickTarget,
    within,
    keepsSelection,
    nestTarget,
    insertionIndex,
    selectionBounds,
    frameSelection,
    clampInto,
    isOutside,
    drawnBox,
    toBoard,
    toScreen,
    readStyle,
    newClasses,
    tailwindFor,
    propOf,
    cssOps,
    sizeModes,
    sizeModeClasses,
    syncSizeModes,
    pastePlan,
    treeShape,
    stableIndex,
    layerIcon,
    outermost,
    gapShifts,
    snap,
    nudge,
    nudgeSlot,
    boardFrameSize,
    dotColor,
    marqueeHits,
    scaleBoxes,
    resizedBox,
    layerDrop,
    layerDropMany,
    frameInFlex,
    unframeOps,
    aboveFrame,
    rowOffsets,
    rowDropAt,
    sizeLabel,
    strokeFill,
    restack,
    outOfFlow,
    standInStyle,
  };
})();
