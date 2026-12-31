// The arithmetic of a sketch's board, apart from any page: which layer is
// under the pointer, where a dragged layer would nest, Frame selection, and
// the Tailwind classes the inspector reads and writes. sketches.js draws it.
(() => {
  const DEFAULT_SIZE = { frame: [240, 160], rect: [100, 100], ellipse: [100, 100] };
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

  /** Every layer inside these (themselves included). */
  function within(items, ids) {
    const all = new Set(ids);
    for (const item of items) if (item.parent && all.has(item.parent)) all.add(item.id);
    return all;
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
  function frameSelection(selected, name) {
    const bounds = selectionBounds(selected.map((item) => item.box));
    return [
      {
        type: "create_draft",
        kind: "frame",
        name,
        x: bounds.x,
        y: bounds.y,
        classes: [`w-${px(bounds.w)}`, `h-${px(bounds.h)}`],
        text: null,
      },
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

  /** The box drawn from `start` to `now`, or the kind's default size for a click. */
  function drawnBox(start, now, kind) {
    const w = Math.abs(now.x - start.x);
    const h = Math.abs(now.y - start.y);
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
  function newClasses(kind, { w, h }) {
    if (kind === "text") {
      const sized = w ? [`w-${px(w)}`] : [];
      return [...sized, "text-[16px]", "text-[#111111]", w ? "whitespace-pre-wrap" : "whitespace-pre"];
    }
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
  function pastePlan({ layers, selected, items, boxes, sketchId, center, duplicate = false, nudge = 16 }) {
    const byId = (id) => items.find((item) => item.id === id) ?? null;
    const isOriginal = (id) => layers.some((layer) => layer.sketch === sketchId && layer.node === id);
    const one = selected.length === 1 ? byId(selected[0]) : null;
    const into = !duplicate && one?.kind === "frame" && !isOriginal(one.id) ? one : null;
    // [parent, index] of each paste into auto layout so far, as its index among the
    // original children: each earlier one at or before a slot moves it on by one.
    const shifted = [];
    const at = (parent, index) => {
      const moved = index + shifted.filter(([where, earlier]) => where === parent && earlier <= index).length;
      shifted.push([parent, index]);
      return moved;
    };
    return layers.map((layer, count) => {
      const paste = (parent, index, x, y) => ({ type: "paste", parent, index, x: round(x), y: round(y), source: layer.jsx });
      if (into) {
        if (readStyle(into.classes).layout) return paste(into.id, at(into.id, into.children.length), 0, 0);
        const offset = layer.offset ?? { x: nudge, y: nudge };
        return paste(into.id, null, offset.x, offset.y);
      }
      const original = layer.sketch === sketchId ? byId(layer.node) : null;
      if (!original) {
        const box = layer.box ?? { w: 0, h: 0 };
        return paste(null, null, center.x - box.w / 2 + count * nudge, center.y - box.h / 2 + count * nudge);
      }
      const parent = original.parent ? byId(original.parent) : null;
      if (parent && readStyle(parent.classes).layout) return paste(parent.id, at(parent.id, parent.children.indexOf(original.id) + 1), 0, 0);
      const box = boxes[original.id] ?? layer.box ?? { x: 0, y: 0 };
      if (!parent) return paste(null, null, box.x + nudge, box.y + nudge);
      const parentBox = boxes[parent.id] ?? { x: 0, y: 0 };
      const offset = layer.offset ?? { x: box.x - parentBox.x, y: box.y - parentBox.y };
      return paste(parent.id, null, offset.x + nudge, offset.y + nudge);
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
    return { rect: "rect", ellipse: "ellipse", text: "text", instance: "component" }[kind] ?? "frame";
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
  function standInStyle(classes) {
    const css = {};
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
    within,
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
    outOfFlow,
    standInStyle,
  };
})();
