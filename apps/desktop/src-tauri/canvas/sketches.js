// SPIKE: Sketches, a free board to draw frames, shapes and text on.
//
// Throwaway, to see and feel Sketches before building them for real. What's
// faked here, plainly:
// - The drawing is rendered by the canvas itself, not by the project's dev
//   server. The "Code" panel shows the draft files and board.json it would
//   write, generated live from the drawing, but nothing is written to disk.
// - The one sketch is kept in this canvas's local storage, not in MergeTray's
//   data folder, so it can go when the app restarts (the canvas's port moves).
// - No inspector (fill, stroke, radius, auto-layout), no Layers drag, no
//   Frame selection, no auto-layout insertion bar, no pause-to-nest.
// - Undo is a plain snapshot per gesture, kept in memory.
//
// It sits over the canvas while a sketch is open and takes the mouse and
// keyboard; the page underneath keeps running.
(() => {
  const STORE = "mergetray-sketch-spike";
  const KINDS = { frame: "Frame", rect: "Rectangle", ellipse: "Ellipse", text: "Text" };
  const TOOLS = [
    ["move", "Move", "V"],
    ["frame", "Frame", "F"],
    ["rect", "Rectangle", "R"],
    ["ellipse", "Ellipse", "O"],
    ["text", "Text", "T"],
    ["hand", "Hand", "H"],
  ];
  const KEYS = Object.fromEntries(TOOLS.map(([tool, , key]) => [key.toLowerCase(), tool]));

  const css = `
    #sketch-list { display: grid; gap: 0; padding: 0 8px 10px; }
    #sketch-list button {
      display: flex; align-items: center; gap: 8px; width: 100%; height: var(--row); min-height: 0;
      padding: 0 12px 0 22px; text-align: left;
    }
    #sketch-list button:hover { background: color-mix(in srgb, var(--text) 6%, transparent); }
    #sketch-list button[aria-current="true"] { background: color-mix(in srgb, var(--on) 16%, transparent); }
    body.sketching #pages button[aria-current="true"] { background: transparent; }
    body.sketching #bar, body.sketching #properties, body.sketching #tree, body.sketching #no-layers,
    body.sketching #collapse, body.sketching #shut, body.sketching #note { display: none !important; }
    #sketch-layers { display: none; flex: 1; overflow: auto; padding: 0 8px 12px; font-size: 12px; }
    body.sketching #sketch-layers { display: block; }
    #sketch-layers div { padding: 4px 8px; border-radius: 5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
    #sketch-layers div[aria-current="true"] { background: color-mix(in srgb, var(--on) 16%, transparent); }
    #sketch-layers .kind { color: var(--quiet); margin-left: 6px; font-size: 11px; }

    #board {
      position: fixed; inset: 0; overflow: hidden; touch-action: none; cursor: default; outline: none;
      background: radial-gradient(circle, var(--dot) 1px, transparent 1.5px) 0 0 / 24px 24px var(--ground);
    }
    #board.drawing { cursor: crosshair; }
    #board.texting { cursor: text; }
    #board.hand, #board.spacing { cursor: grab; }
    #board.panning { cursor: grabbing; }
    #board-world { position: absolute; top: 0; left: 0; transform-origin: 0 0; }
    .sk { position: absolute; box-sizing: border-box; }
    .sk[data-kind="frame"] { background: #fff; }
    .sk[data-kind="rect"] { background: #d9d9d9; }
    .sk[data-kind="ellipse"] { background: #d9d9d9; border-radius: 50%; }
    .sk[data-kind="text"] {
      color: #111; font: 16px/1.4 system-ui, sans-serif; white-space: pre-wrap; min-width: 4px;
    }
    .sk[data-kind="text"][data-auto] { white-space: pre; }
    .sk[data-kind="text"][contenteditable] { -webkit-user-select: text; user-select: text; outline: none; cursor: text; }
    .sk .label {
      position: absolute; left: 0; bottom: 100%; padding-bottom: calc(3px / var(--zoom));
      font: calc(11px / var(--zoom)) system-ui, sans-serif; color: var(--quiet); white-space: nowrap;
    }
    .sk.hover { outline: calc(1px / var(--zoom)) solid var(--on); }
    .sk.selected { outline: calc(1.5px / var(--zoom)) solid var(--on); }
    .sk.into { outline: calc(2.5px / var(--zoom)) solid var(--on); background-color: color-mix(in srgb, var(--on) 6%, #fff); }
    .handle {
      position: absolute; z-index: 1; width: calc(8px / var(--zoom)); height: calc(8px / var(--zoom));
      margin: calc(-4px / var(--zoom)); background: #fff; border: calc(1px / var(--zoom)) solid var(--on); box-sizing: border-box;
    }
    #board-hint, #board-into {
      position: fixed; z-index: 3; pointer-events: none; padding: 2px 7px; border-radius: 4px; font-size: 11px; white-space: nowrap;
    }
    #board-hint { background: var(--panel); color: var(--text); border: 1px solid var(--line); }
    #board-into { background: var(--on); color: #fff; }
    #board-tools {
      position: fixed; z-index: 2; left: 50%; bottom: 16px; transform: translateX(-50%); display: flex; gap: 2px;
      padding: 5px; background: var(--panel); border: 1px solid var(--line); border-radius: 10px;
      box-shadow: 0 4px 16px rgb(0 0 0 / 0.15);
    }
    #board-tools button { min-height: 0; height: 28px; padding: 0 10px; font-size: 12px; border-color: transparent; }
    #board-tools button[aria-pressed="true"] { background: color-mix(in srgb, var(--on) 16%, transparent); }
    #board-tools kbd { margin-left: 4px; font: inherit; color: var(--quiet); }
    #sketch-code { --wide: 400px; left: auto; right: 12px; }
    #sketch-code pre {
      flex: 1; margin: 0; padding: 0 16px 16px; overflow: auto; font: 11px/1.5 ui-monospace, Menlo, monospace;
      white-space: pre; -webkit-user-select: text; user-select: text;
    }
    #sketch-code p { margin: 0 16px 10px; font-size: 11.5px; color: var(--quiet); }
  `;

  /** One sketch: its items, each placed in its parent frame, or on the board. Array order is stacking order. */
  const empty = () => ({ name: "Sketch 1", items: [], next: 1 });
  let sketch = empty();
  try {
    const saved = JSON.parse(localStorage.getItem(STORE) ?? "null");
    if (saved && Array.isArray(saved.items)) sketch = saved;
  } catch {
    // Nothing kept, or storage is off: start empty.
  }
  const keep = () => {
    try {
      localStorage.setItem(STORE, JSON.stringify(sketch));
    } catch {
      // Storage is off; it lasts as long as the canvas.
    }
  };

  let open = false;
  let tool = "move";
  let selected = null;
  let editing = null; // the text being typed in
  let spacing = false; // while Space is held: the hand
  const view = { x: 0, y: 0, zoom: 1 };
  const undo = [];
  const redo = [];
  const snapshot = () => {
    undo.push(JSON.stringify(sketch));
    if (undo.length > 100) undo.shift();
    redo.length = 0;
  };

  const byId = (id) => sketch.items.find((item) => item.id === id) ?? null;
  const childrenOf = (id) => sketch.items.filter((item) => item.parent === id);
  const descendants = (id) => childrenOf(id).flatMap((child) => [child, ...descendants(child.id)]);
  /** Where an item's top-left is on the board, through its frames. */
  const worldOf = (item) => {
    let x = item.x;
    let y = item.y;
    for (let up = byId(item.parent); up; up = byId(up.parent)) {
      x += up.x;
      y += up.y;
    }
    return { x, y };
  };
  const toWorld = (clientX, clientY) => ({ x: (clientX - view.x) / view.zoom, y: (clientY - view.y) / view.zoom });

  /* Markup */
  const el = (tag, props = {}, ...children) => {
    const element = Object.assign(document.createElement(tag), props);
    element.append(...children);
    return element;
  };
  document.head.append(el("style", { textContent: css }));

  const listToggle = el("button", { type: "button", className: "part-toggle", id: "sketches-toggle" });
  listToggle.setAttribute("aria-expanded", "true");
  listToggle.innerHTML = `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M3.5 2 6.5 5 3.5 8" /></svg>Sketches`;
  const list = el("div", { id: "sketch-list" });
  const section = el("section", { className: "part", id: "sketches" }, el("header", {}, listToggle), list);
  section.setAttribute("aria-label", "Sketches");
  document.querySelector('#layers section[aria-label="Screens"]').after(section);
  const sketchLayers = el("div", { id: "sketch-layers" });
  document.getElementById("tree").after(sketchLayers);

  const world = el("div", { id: "board-world" });
  const board = el("div", { id: "board", tabIndex: -1 }, world);
  board.hidden = true;
  document.getElementById("space").after(board);
  const hint = el("div", { id: "board-hint", hidden: true });
  const into = el("div", { id: "board-into", hidden: true });
  const toolbar = el("div", { id: "board-tools", role: "toolbar", hidden: true });
  toolbar.setAttribute("aria-label", "Sketch tools");
  for (const [name, label, key] of TOOLS) {
    const button = el("button", { type: "button", className: "button", title: `${label} (${key})` }, label, el("kbd", { textContent: key }));
    button.dataset.tool = name;
    toolbar.append(button);
  }
  const code = el("pre");
  const codePanel = el(
    "aside",
    { id: "sketch-code", className: "side", hidden: true },
    el("header", {}, el("h2", { textContent: "Code" })),
    el("p", { textContent: "What the drafts would be. Not written yet: this spike draws on the canvas." }),
    code,
  );
  document.body.append(hint, into, toolbar, codePanel);

  /* Drawing it */
  let gesture = false; // while the pointer is down: no saving or Code panel until it's let go
  /** The view only (pan, zoom, cursor, tool): no rebuild, nothing to save. */
  function renderView() {
    world.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
    world.style.setProperty("--zoom", view.zoom);
    board.style.backgroundPosition = `${view.x}px ${view.y}px`;
    board.style.backgroundSize = `${24 * view.zoom}px ${24 * view.zoom}px`;
    board.className = [
      tool === "hand" && "hand",
      spacing && "spacing",
      (tool === "frame" || tool === "rect" || tool === "ellipse") && "drawing",
      tool === "text" && "texting",
    ]
      .filter(Boolean)
      .join(" ");
    for (const button of toolbar.children) button.setAttribute("aria-pressed", String(button.dataset.tool === tool));
  }
  function render() {
    renderView();
    if (editing) return; // keep what's being typed
    const nodes = new Map();
    for (const item of sketch.items) {
      const node = el("div", { className: "sk" });
      node.dataset.id = item.id;
      node.dataset.kind = item.kind;
      Object.assign(node.style, { left: `${item.x}px`, top: `${item.y}px` });
      if (item.kind === "text") {
        node.textContent = item.text;
        if (item.w) node.style.width = `${item.w}px`;
        else node.dataset.auto = "";
      } else Object.assign(node.style, { width: `${item.w}px`, height: `${item.h}px` });
      if (item.kind === "frame" && !item.parent) node.append(el("div", { className: "label", textContent: item.name }));
      if (item.id === selected) {
        node.classList.add("selected");
        const sides = item.kind === "text" ? ["e", "w"] : ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
        for (const side of sides) {
          const handle = el("div", { className: "handle" });
          handle.dataset.side = side;
          Object.assign(handle.style, {
            left: side.includes("w") ? "0" : side.includes("e") ? "100%" : "50%",
            top: side.includes("n") ? "0" : side.includes("s") ? "100%" : "50%",
            cursor: `${side}-resize`,
          });
          node.append(handle);
        }
      }
      nodes.set(item.id, node);
    }
    world.replaceChildren();
    for (const item of sketch.items) (nodes.get(item.parent) ?? world).append(nodes.get(item.id));
    drawLayers();
    if (gesture) return;
    drawCode();
    keep();
  }

  function drawLayers() {
    const rows = [];
    const walk = (parent, depth) => {
      // Top of the stack first, as in Layers.
      for (const item of childrenOf(parent).reverse()) {
        const row = el("div", {}, item.name, el("span", { className: "kind", textContent: KINDS[item.kind] }));
        row.style.paddingLeft = `${8 + depth * 14}px`;
        row.setAttribute("aria-current", String(item.id === selected));
        rows.push(row);
        walk(item.id, depth + 1);
      }
    };
    walk(null, 0);
    sketchLayers.replaceChildren(...(rows.length ? rows : [el("div", { textContent: "Draw something with F, R, O or T." })]));
  }

  /* The code it would write: each top-level item is its own draft, its board place in board.json. */
  const px = (n) => `[${Math.round(n)}px]`;
  const slug = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  const pascal = (name) => name.replace(/(^|[^a-zA-Z0-9]+)([a-zA-Z0-9])/g, (_, __, c) => c.toUpperCase()).replace(/^\d/, "_$&");
  const escapeText = (text) => text.replace(/[{}<>]/g, (c) => `{${JSON.stringify(c)}}`);
  function jsx(item, depth, root) {
    const pad = "  ".repeat(depth);
    const classes = [];
    if (!root) classes.push("absolute", `left-${px(item.x)}`, `top-${px(item.y)}`);
    else if (item.kind === "frame") classes.push("relative");
    if (item.kind !== "text" || item.w) classes.push(`w-${px(item.w)}`);
    if (item.kind !== "text") classes.push(`h-${px(item.h)}`);
    if (item.kind === "frame") classes.push("bg-white");
    if (item.kind === "rect" || item.kind === "ellipse") classes.push("bg-[#d9d9d9]");
    if (item.kind === "ellipse") classes.push("rounded-full");
    if (item.kind === "text") classes.push("text-base", item.w ? "whitespace-pre-wrap" : "whitespace-pre");
    const tag = item.kind === "text" ? "p" : "div";
    const attrs = `className="${classes.join(" ")}" data-mt-node="${item.id}" data-mt-name="${item.name}"`;
    if (item.kind === "text") return `${pad}<p ${attrs}>${escapeText(item.text)}</p>`;
    const kids = childrenOf(item.id);
    if (!kids.length) return `${pad}<${tag} ${attrs} />`;
    return [`${pad}<${tag} ${attrs}>`, ...kids.map((kid) => jsx(kid, depth + 1, false)), `${pad}</${tag}>`].join("\n");
  }
  function drawCode() {
    const folder = `.mergetray/drafts/${slug(sketch.name)}`;
    const tops = childrenOf(null);
    const files = tops.map((item) =>
      [
        `// ${folder}/${slug(item.name)}.draft.tsx`,
        `export default function ${pascal(item.name)}() {`,
        "  return (",
        jsx(item, 2, true),
        "  );",
        "}",
      ].join("\n"),
    );
    const placed = Object.fromEntries(tops.map((item) => [slug(item.name), { x: Math.round(item.x), y: Math.round(item.y) }]));
    files.push(`// ${folder}/board.json\n${JSON.stringify({ drafts: placed }, null, 2)}`);
    code.textContent = files.join("\n\n");
  }

  /* Opening and closing */
  function drawList() {
    const button = el("button", { type: "button", textContent: sketch.name });
    button.setAttribute("aria-current", String(open));
    list.replaceChildren(button);
  }
  function show(on) {
    if (on === open) return;
    open = on;
    if (!on) finishEditing();
    document.body.classList.toggle("sketching", on);
    board.hidden = !on;
    toolbar.hidden = !on;
    codePanel.hidden = !on;
    hint.hidden = true;
    into.hidden = true;
    drawList();
    if (on) {
      if (!view.placed) {
        const layers = document.getElementById("layers");
        Object.assign(view, { x: layers.offsetWidth + 80, y: 120, placed: true });
      }
      render();
      board.focus();
    }
  }
  list.addEventListener("click", () => {
    show(true);
    board.focus(); // already open: the keys go back to the board
  });
  listToggle.addEventListener("click", () => {
    const shown = list.hidden;
    list.hidden = !shown;
    listToggle.setAttribute("aria-expanded", String(shown));
  });
  // A screen or a component goes back to the page; the canvas does the rest.
  document.getElementById("layers").addEventListener(
    "click",
    (event) => {
      if (event.target.closest("button[data-route], button[data-component]")) show(false);
    },
    true,
  );
  toolbar.addEventListener("click", (event) => {
    const button = event.target.closest("button[data-tool]");
    if (button) setTool(button.dataset.tool);
  });
  function setTool(next) {
    finishEditing();
    tool = next;
    render();
    board.focus();
  }

  /* Text */
  // A new text's undo step is the one drawing it took; editing one already there takes its own.
  let editBefore = null;
  function startEditing(item, selectAll, fresh = false) {
    editBefore = fresh ? null : { saved: JSON.stringify(sketch), text: item.text };
    selected = item.id;
    render();
    const node = world.querySelector(`[data-id="${item.id}"]`);
    for (const handle of node.querySelectorAll(".handle")) handle.remove();
    node.contentEditable = "plaintext-only";
    editing = item.id;
    node.focus();
    const range = document.createRange();
    range.selectNodeContents(node);
    if (!selectAll) range.collapse(false);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
  }
  function finishEditing() {
    if (!editing) return;
    const item = byId(editing);
    const node = world.querySelector(`[data-id="${editing}"]`);
    editing = null;
    const before = editBefore;
    editBefore = null;
    if (item && node) {
      const text = node.innerText.replace(/\n$/, "");
      if (before && (text !== before.text || !text.trim())) {
        undo.push(before.saved);
        if (undo.length > 100) undo.shift();
        redo.length = 0;
      }
      if (text.trim()) item.text = text;
      else {
        sketch.items = sketch.items.filter((each) => each !== item);
        selected = null;
      }
    }
    getSelection().removeAllRanges();
    render();
  }

  /* The mouse */
  const hitItem = (event) => {
    const node = event.target.closest?.(".sk");
    return node ? byId(node.dataset.id) : null;
  };
  /** The deepest frame under the pointer that isn't `moving` or inside it. */
  const frameAt = (clientX, clientY, moving) => {
    const skip = moving ? new Set([moving.id, ...descendants(moving.id).map((each) => each.id)]) : new Set();
    for (const node of document.elementsFromPoint(clientX, clientY)) {
      if (!node.classList.contains("sk") || node.dataset.kind !== "frame" || skip.has(node.dataset.id)) continue;
      return byId(node.dataset.id);
    }
    return null;
  };
  const named = (kind) => `${KINDS[kind]} ${sketch.next++}`;
  const showHint = (text, event) => {
    hint.hidden = !text;
    if (!text) return;
    hint.textContent = text;
    Object.assign(hint.style, { left: `${event.clientX + 14}px`, top: `${event.clientY + 16}px` });
  };
  const showInto = (frame) => {
    for (const node of world.querySelectorAll(".into")) node.classList.remove("into");
    into.hidden = !frame;
    if (!frame) return;
    const node = world.querySelector(`[data-id="${frame.id}"]`);
    node.classList.add("into");
    const box = node.getBoundingClientRect();
    into.textContent = `Into ${frame.name}`;
    Object.assign(into.style, { left: `${box.left}px`, top: `${box.top - 22}px` });
  };

  function follow(event, { move, end }) {
    board.setPointerCapture(event.pointerId);
    gesture = true;
    const onMove = (next) => move(next);
    const onEnd = (last) => {
      board.removeEventListener("pointermove", onMove);
      board.removeEventListener("pointerup", onEnd);
      board.removeEventListener("pointercancel", onEnd);
      gesture = false;
      end(last);
    };
    board.addEventListener("pointermove", onMove);
    board.addEventListener("pointerup", onEnd);
    board.addEventListener("pointercancel", onEnd);
  }

  board.addEventListener("pointerdown", (event) => {
    if (editing && event.target.closest(`[data-id="${editing}"]`)) return; // placing the caret
    finishEditing();
    if (event.button === 1 || tool === "hand" || spacing) return panFrom(event);
    if (event.button !== 0) return;
    const at = toWorld(event.clientX, event.clientY);
    const handle = event.target.closest(".handle");
    if (handle && selected) return resizeFrom(event, byId(selected), handle.dataset.side);
    if (tool === "move") {
      const item = hitItem(event);
      if (selected !== (item?.id ?? null)) {
        selected = item?.id ?? null;
        render();
      }
      if (item) moveFrom(event, item);
      return;
    }
    drawFrom(event, at);
  });

  function panFrom(event) {
    const from = { x: event.clientX - view.x, y: event.clientY - view.y };
    board.classList.add("panning");
    follow(event, {
      move: (next) => {
        view.x = next.clientX - from.x;
        view.y = next.clientY - from.y;
        renderView();
      },
      end: () => board.classList.remove("panning"),
    });
  }

  /** Draws a new item. Drawn inside a frame, it goes in that frame. */
  function drawFrom(event, at) {
    snapshot();
    const kind = tool;
    const parent = frameAt(event.clientX, event.clientY, null);
    const origin = parent ? worldOf(parent) : { x: 0, y: 0 };
    const item = { id: `n${sketch.next}`, kind, name: named(kind), parent: parent?.id ?? null, x: at.x - origin.x, y: at.y - origin.y, w: 0, h: 0 };
    if (kind === "text") Object.assign(item, { text: "Text", w: null, h: null });
    sketch.items.push(item);
    selected = item.id;
    let moved = false;
    render();
    follow(event, {
      move: (next) => {
        const now = toWorld(next.clientX, next.clientY);
        if (!moved && Math.hypot(now.x - at.x, now.y - at.y) * view.zoom < 4) return;
        moved = true;
        item.x = Math.min(at.x, now.x) - origin.x;
        item.y = Math.min(at.y, now.y) - origin.y;
        item.w = Math.abs(now.x - at.x);
        if (kind !== "text") item.h = Math.abs(now.y - at.y);
        render();
      },
      end: () => {
        // A click, or a drag too thin to see or grab, gets the default size.
        const MIN = 8;
        if (kind === "text") {
          // Too narrow to wrap sensibly: placed where it was pressed, hugging its text.
          if (moved && item.w < 24) Object.assign(item, { x: at.x - origin.x, y: at.y - origin.y, w: null });
        } else if (!moved || item.w < MIN || item.h < MIN) {
          const [w, h] = kind === "frame" ? [240, 160] : [100, 100];
          Object.assign(item, { x: at.x - origin.x, y: at.y - origin.y, w, h });
        }
        tool = "move";
        render();
        if (kind === "text") startEditing(item, true, true);
      },
    });
  }

  /**
   * Moves an item freely. It stays in its frame (or on the board) unless ⌥ is
   * held as it's let go: then it goes into the frame under the pointer, or
   * onto the board when there's none, keeping its place on screen.
   */
  let lastDown = { id: null, at: 0 }; // a second click on a text types in it
  function moveFrom(event, item) {
    const start = { x: event.clientX, y: event.clientY, ix: item.x, iy: item.y };
    let moved = false;
    let target; // undefined: stays where it is
    const look = (next) => {
      const frame = frameAt(next.clientX, next.clientY, item);
      if (next.altKey) {
        target = frame ?? null;
        if (target?.id === item.parent) target = undefined;
        showInto(target ?? null);
        showHint(target === null && item.parent ? "Let go to put it on the board" : "", next);
      } else {
        target = undefined;
        showInto(null);
        showHint(frame && frame.id !== item.parent ? "Hold ⌥ to put inside" : "", next);
      }
    };
    follow(event, {
      move: (next) => {
        const dx = (next.clientX - start.x) / view.zoom;
        const dy = (next.clientY - start.y) / view.zoom;
        if (!moved && Math.hypot(dx, dy) * view.zoom < 4) return;
        if (!moved) snapshot();
        moved = true;
        item.x = start.ix + dx;
        item.y = start.iy + dy;
        render();
        look(next);
      },
      end: (last) => {
        showHint("", last);
        showInto(null);
        if (moved) {
          look(last); // ⌥ may have changed since the last move
          showHint("", last);
          showInto(null);
          if (target !== undefined) nest(item, target);
          render();
        } else if (item.kind === "text" && lastDown.id === item.id && event.timeStamp - lastDown.at < 450) startEditing(item, false);
        lastDown = { id: item.id, at: event.timeStamp };
      },
    });
  }

  /** Puts an item in a frame, or on the board, where it is on screen, on top of what's there. */
  function nest(item, frame) {
    const at = worldOf(item);
    const origin = frame ? worldOf(frame) : { x: 0, y: 0 };
    item.parent = frame?.id ?? null;
    item.x = at.x - origin.x;
    item.y = at.y - origin.y;
    sketch.items = [...sketch.items.filter((each) => each !== item), item];
    // Its children move with it, so they keep their order above it.
    const kids = descendants(item.id);
    sketch.items = [...sketch.items.filter((each) => !kids.includes(each)), ...kids];
  }

  function resizeFrom(event, item, side) {
    snapshot();
    const start = { x: event.clientX, y: event.clientY, ix: item.x, iy: item.y, w: item.w ?? 0, h: item.h ?? 0 };
    if (item.kind === "text" && !item.w) {
      start.w = world.querySelector(`[data-id="${item.id}"]`).offsetWidth;
    }
    follow(event, {
      move: (next) => {
        const dx = (next.clientX - start.x) / view.zoom;
        const dy = (next.clientY - start.y) / view.zoom;
        if (side.includes("e")) item.w = Math.max(1, start.w + dx);
        if (side.includes("w")) {
          item.w = Math.max(1, start.w - dx);
          item.x = start.ix + start.w - item.w;
        }
        if (item.kind !== "text") {
          if (side.includes("s")) item.h = Math.max(1, start.h + dy);
          if (side.includes("n")) {
            item.h = Math.max(1, start.h - dy);
            item.y = start.iy + start.h - item.h;
          }
        }
        render();
      },
      end: () => render(),
    });
  }

  board.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : 1;
      if (event.ctrlKey || event.metaKey) {
        const next = Math.min(4, Math.max(0.1, view.zoom * Math.exp(-event.deltaY * unit * 0.01)));
        view.x = event.clientX - ((event.clientX - view.x) * next) / view.zoom;
        view.y = event.clientY - ((event.clientY - view.y) * next) / view.zoom;
        view.zoom = next;
      } else {
        view.x -= event.deltaX * unit;
        view.y -= event.deltaY * unit;
      }
      renderView();
    },
    { passive: false },
  );
  board.addEventListener("pointermove", (event) => {
    if (event.buttons) return;
    for (const node of world.querySelectorAll(".hover")) node.classList.remove("hover");
    if (tool === "move") event.target.closest?.(".sk:not(.selected)")?.classList.add("hover");
  });
  // A trackpad pinch in the desktop app's web view: the board's, not the canvas's.
  let pinch = 1;
  for (const type of ["gesturestart", "gesturechange"]) {
    addEventListener(
      type,
      (event) => {
        if (!open) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        if (type === "gesturestart") pinch = view.zoom;
        else {
          view.zoom = Math.min(4, Math.max(0.1, pinch * event.scale));
          renderView();
        }
      },
      true,
    );
  }

  /* Undo and redo: the sketch's own while it's open, never the canvas's code edits. */
  function stepSketch(way) {
    const [from, to] = way === "redo" ? [redo, undo] : [undo, redo];
    const back = from.pop();
    if (!back) return;
    to.push(JSON.stringify(sketch));
    sketch = JSON.parse(back);
    if (!byId(selected)) selected = null;
    render();
  }
  // In the desktop app, ⌘Z goes to the Edit menu, which calls window.mergetrayUndo
  // (undo.rs). The canvas defines it after this script runs, so hold on to its
  // version and answer for the board while a sketch is open.
  let canvasUndo;
  Object.defineProperty(window, "mergetrayUndo", {
    configurable: true,
    get: () => (way) => {
      if (!open) return canvasUndo?.(way);
      // Typing (a text on the board, or a field) goes back and forth on its own.
      if (editing || document.activeElement?.closest?.("input, textarea")) return document.execCommand(way);
      stepSketch(way);
    },
    set: (inner) => {
      canvasUndo = inner;
    },
  });

  /* The keyboard: the board's while it's open, so the canvas's own keys stay out. */
  // Not Space: held, it's the hand wherever focus is; Enter still presses panel buttons.
  const PANEL_KEYS = new Set(["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter", "Tab"]);
  addEventListener(
    "keydown",
    (event) => {
      if (!open) return;
      // Fields keep every key; the left panel keeps the ones it moves and presses with.
      // Either way the canvas's window keys are kept out below, once the target has had them.
      if (!editing && event.target.closest?.("input, textarea, select")) return;
      if (!editing && event.target.closest?.("#layers") && PANEL_KEYS.has(event.key)) return;
      event.stopImmediatePropagation();
      if (editing) {
        if (event.key === "Escape") {
          event.preventDefault();
          finishEditing();
        }
        return;
      }
      const mod = event.metaKey || event.ctrlKey;
      if (mod && event.key.toLowerCase() === "z") {
        // The browser preview's way; the desktop app's comes through mergetrayUndo.
        event.preventDefault();
        return stepSketch(event.shiftKey ? "redo" : "undo");
      }
      if (mod && (event.key === "=" || event.key === "-" || event.key === "0")) {
        event.preventDefault();
        view.zoom = event.key === "0" ? 1 : Math.min(4, Math.max(0.1, view.zoom * (event.key === "=" ? 1.25 : 0.8)));
        return renderView();
      }
      if (mod || event.altKey) return;
      if (event.key === " ") {
        event.preventDefault();
        spacing = true;
        return renderView();
      }
      if (event.key === "Escape") {
        if (tool !== "move") tool = "move";
        else selected = null;
        return render();
      }
      if ((event.key === "Backspace" || event.key === "Delete") && selected) {
        event.preventDefault();
        snapshot();
        const gone = new Set([selected, ...descendants(selected).map((each) => each.id)]);
        sketch.items = sketch.items.filter((item) => !gone.has(item.id));
        selected = null;
        return render();
      }
      if (event.key === "Enter" && byId(selected)?.kind === "text") {
        event.preventDefault();
        return startEditing(byId(selected), true);
      }
      const next = KEYS[event.key.toLowerCase()];
      if (next) setTool(next);
    },
    true,
  );
  // Registered before the canvas's own window keydown, so this runs first and keeps
  // what the panel and fields let through from reaching the hidden page (arrows
  // walking its selection, V/H switching its tool, 0 fitting it, Escape).
  addEventListener("keydown", (event) => {
    if (open) event.stopImmediatePropagation();
  });
  addEventListener(
    "keyup",
    (event) => {
      // Every keyup goes on to the canvas too, so keys held as the board opened (Z's loupe) still let go.
      if (!open) return;
      if (event.key === " " && spacing) {
        event.preventDefault(); // a focused panel button isn't pressed by letting go of the hand
        spacing = false;
        renderView();
      }
    },
    true,
  );

  drawList();
})();
