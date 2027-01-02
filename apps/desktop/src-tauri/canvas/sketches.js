// Sketches: free design boards in the canvas's left panel. Open one to draw
// frames, rectangles, ellipses and text on it, nest them, give them fills,
// strokes, radius and auto-layout, and turn a frame into a component.
//
// The drawing is real code: each top-level item is a draft file the core
// writes (EditDraft), rendered by the app's own dev server at
// /mergetray/drafts/<sketch> in this canvas's board frame. The helper in that
// frame says where each layer is and shows a gesture's preview until the
// render lands. Everything this draws over the frame (selection, handles,
// labels, hints) is a fixed set of elements moved with transforms from state
// once per animation frame, so dragging and resizing leave no trails.
(() => {
  const B = globalThis.sketchBoard;
  const KEY = typeof window.mergetrayCanvasKey === "string" ? window.mergetrayCanvasKey : null;
  const HEADERS = { "X-Canvas": "1", "X-Canvas-Key": KEY ?? "" };
  const KINDS = { frame: "Frame", rect: "Rectangle", ellipse: "Ellipse", text: "Text", instance: "Instance", line: "Line", polygon: "Polygon", star: "Star" };
  // The tool bar's groups (toolbar.js), as a page's tools are in canvas.html.
  const NOT_YET = "Not in sketches yet";
  const TOOL_GROUPS = [
    { name: "Move", tools: [{ id: "move", name: "Move", key: "V" }, { id: "hand", name: "Hand", key: "H" }] },
    { name: "Frame", tools: [{ id: "frame", name: "Frame", key: "F" }] },
    {
      name: "Shapes",
      tools: [
        { id: "rect", name: "Rectangle", key: "R" },
        { id: "line", name: "Line", key: "L" },
        // An arrowhead needs an SVG marker with an id a copy would share; an image needs its file kept with the sketch.
        { id: "arrow", name: "Arrow", key: "⇧L", disabled: NOT_YET },
        { id: "ellipse", name: "Ellipse", key: "O" },
        { id: "polygon", name: "Polygon" },
        { id: "star", name: "Star" },
        { id: "image", name: "Image/video…", key: "⇧⌘K", disabled: NOT_YET },
      ],
    },
    { name: "Text", tools: [{ id: "text", name: "Text", key: "T" }] },
  ];
  // What the drawing tools make.
  const DRAWN = new Set(["frame", "rect", "ellipse", "line", "polygon", "star"]);
  const SIDES = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
  // The selection's box and handles while a layer is being moved: hidden for
  // now, back once the drop settles. True shows them during the move again.
  // (Resizing keeps them: the handle being dragged needs its box.)
  const SHOW_BOX_WHILE_MOVING = false;
  const MOST_SELECTED = 64;

  const css = `
    #sketches-section .sketch-list { display: grid; padding: 0 8px 10px; }
    #sketches-section .sketch-row { position: relative; display: flex; align-items: center; height: var(--row, 28px); border-radius: 6px; }
    #sketches-section .sketch-row > button.open { flex: 1; min-width: 0; height: 100%; padding: 0 30px 0 22px; text-align: left; border: 0; background: none; color: inherit; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #sketches-section .sketch-row:hover { background: color-mix(in srgb, var(--text) 6%, transparent); }
    #sketches-section .sketch-row[aria-current="true"] { background: color-mix(in srgb, var(--on) 16%, transparent); }
    #sketches-section .sketch-row .elsewhere { color: var(--quiet); font-size: 11px; margin-left: 6px; }
    #sketches-section .sketch-row .remove { position: absolute; right: 4px; width: 22px; height: 22px; min-height: 0; padding: 0; border: 0; background: none; color: var(--quiet); visibility: hidden; }
    #sketches-section .sketch-row:hover .remove { visibility: visible; }
    #sketches-section .sketch-row input { flex: 1; margin: 0 4px 0 18px; font: inherit; }
    #sketches-section .add { margin-left: auto; width: 22px; height: 22px; min-height: 0; padding: 0; border: 0; background: none; color: var(--quiet); font-size: 16px; }
    #sketches-section .none { margin: 0 16px 10px 22px; color: var(--quiet); font-size: 12px; }
    #sketches-section .sketch-row.drop-before { box-shadow: inset 0 2px 0 var(--on); }
    #sketches-section .sketch-row.drop-after { box-shadow: inset 0 -2px 0 var(--on); }
    /* The page's canvas goes; its inspector and Layers stay, showing the board (canvas.html). */
    body.sketching #space, body.sketching #bar, body.sketching #collapse, body.sketching #note,
    body.sketching #screen, body.sketching #props, body.sketching #undo-all, body.sketching #unwritten,
    body.sketching #no-properties { display: none !important; }
    #sketch-actions { display: grid; gap: 8px; padding: 0 16px 14px; }
    #sketch-actions[hidden] { display: none; }
    #sketch-actions p { margin: 0; font-size: 12px; color: var(--quiet); }
    #sketch-actions p.error { color: #d33; white-space: pre-wrap; }
    #sketch-actions .buttons { display: flex; flex-wrap: wrap; gap: 6px; }
    /* Dragging rows in Layers: the others slide (translate, over the canvas's transform), a gap
       shows where the row lands and how deep, and the row itself follows the pointer, lifted. */
    #rows.rows-dragging .row { transition: transform 260ms var(--ease), translate 150ms cubic-bezier(0.2, 0.9, 0.25, 1), background-color 120ms, box-shadow 120ms; }
    #rows.rows-settle .row, #rows.calm .row, #rows.calm .row-gap { transition: none !important; }
    #rows .row.row-held { opacity: 0; pointer-events: none; }
    #rows .row.drop-into { box-shadow: inset 0 0 0 1.5px var(--on); border-radius: 6px; background: color-mix(in srgb, var(--on) 12%, transparent); }
    #rows .row-gap { position: absolute; top: 0; left: calc(8px + var(--gap-indent, 0px)); right: 8px; height: var(--row, 32px); border-radius: 6px; pointer-events: none;
      background: color-mix(in srgb, var(--on) 9%, transparent); box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--on) 30%, transparent);
      transition: transform 150ms cubic-bezier(0.2, 0.9, 0.25, 1), left 120ms cubic-bezier(0.3, 1.4, 0.5, 1); }
    .row-ghost { position: fixed !important; z-index: 30; margin: 0; pointer-events: none; border-radius: 7px; background: var(--panel); color: var(--text);
      box-shadow: 0 12px 30px rgb(0 0 0 / 0.22), 0 2px 8px rgb(0 0 0 / 0.12); scale: 1.03; rotate: -1.2deg; opacity: 0.97;
      transition: scale 160ms cubic-bezier(0.34, 1.45, 0.64, 1), rotate 160ms, box-shadow 160ms; }
    .row-ghost.gliding { transition: translate 190ms cubic-bezier(0.22, 1, 0.36, 1), scale 190ms, rotate 190ms, box-shadow 190ms; scale: 1; rotate: 0deg;
      box-shadow: 0 0 0 rgb(0 0 0 / 0); }
    .row-ghost.calm, .row-ghost.calm.gliding { transition: none; scale: 1; rotate: 0deg; }
    /* Several rows: a stack, with how many. */
    .row-ghost.stack::after { content: ""; position: absolute; inset: 0; z-index: -1; translate: 4px 4px; border-radius: inherit; background: var(--panel);
      box-shadow: 0 2px 8px rgb(0 0 0 / 0.14); }
    .row-ghost .count { position: absolute; right: 8px; top: 7px; min-width: 18px; height: 18px; padding: 0 5px; border-radius: 9px; background: var(--on); color: #fff;
      font: 600 11px/18px system-ui, sans-serif; text-align: center; }
    @keyframes row-landed { from { background: color-mix(in srgb, var(--on) 30%, transparent); } to { background: transparent; } }
    #rows .row.row-landed { animation: row-landed 700ms ease-out; }
    @media (prefers-reduced-motion: reduce) { #rows .row.row-landed { animation: none; } }
    body.sketching #pages [aria-current="true"] { background: transparent; }

    #board { position: fixed; inset: 0; overflow: hidden; touch-action: none; outline: none; cursor: default;
      background: radial-gradient(circle, var(--board-dot, var(--dot)) 1px, transparent 1.5px) 0 0 / 24px 24px var(--board-ground, var(--ground)); }
    /* A layer under the pointer can be picked up; one held is being moved. */
    #board.over-layer { cursor: grab; }
    #board.dragging, #board.dragging * { cursor: grabbing !important; }
    #board.drawing { cursor: crosshair; }
    #board.texting { cursor: text; }
    #board.hand, #board.spacing { cursor: grab; }
    #board.panning { cursor: grabbing; }
    /* No will-change here: it would pin the whole board, frame and all, in one composited layer,
       which a large board can push past a web view's layer size limit and cut off. */
    #board-world { position: absolute; left: 0; top: 0; transform-origin: 0 0; }
    #board-page { position: absolute; border: 0; background: transparent; pointer-events: none; color-scheme: normal; }
    /* Screen-space marks, each moved with a transform from state; none are painted onto the page. */
    #board-marks { position: absolute; inset: 0; pointer-events: none; contain: strict; }
    #board-marks > * { position: absolute; left: 0; top: 0; transform-origin: 0 0; will-change: transform; box-sizing: border-box; }
    #board-marks .box { border: 1px solid var(--on); }
    #board-marks .box.hover { border-width: 1px; }
    /* Several layers: each outlined lightly, one box around them all. */
    /* Lighter than the box around them all, so they don't read as a layer's own border. */
    #board-marks .box.also { border-color: color-mix(in srgb, var(--on) 30%, transparent); }
    #board-marks .box.marquee { border: 1px solid var(--on); background: color-mix(in srgb, var(--on) 8%, transparent); }
    #rows .row.also { background: color-mix(in srgb, var(--on) 12%, transparent); }
    #board-marks .box.into { border: 1.5px solid var(--on); border-radius: 3px; background: color-mix(in srgb, var(--on) 7%, transparent);
      box-shadow: 0 0 0 4px color-mix(in srgb, var(--on) 16%, transparent); }
    #board-marks .box.ghost { border: 1px dashed var(--on); background: color-mix(in srgb, var(--on) 8%, transparent); }
    #board-marks .handle { width: 8px; height: 8px; margin: -4px 0 0 -4px; background: #fff; border: 1px solid var(--on); pointer-events: auto; }
    /* The insertion bar: the accent color, with a round cap at each end. */
    #board-marks .bar { background: var(--on); border-radius: 2px; box-shadow: 0 0 0 1px var(--panel); }
    #board-marks .bar::before, #board-marks .bar::after { content: ""; position: absolute; width: 7px; height: 7px; border-radius: 50%;
      background: var(--on); box-shadow: 0 0 0 1.5px var(--panel); }
    #board-marks .bar.across::before { left: -3.5px; top: calc(50% - 3.5px); }
    #board-marks .bar.across::after { right: -3.5px; top: calc(50% - 3.5px); }
    #board-marks .bar.down::before { top: -3.5px; left: calc(50% - 3.5px); }
    #board-marks .bar.down::after { bottom: -3.5px; left: calc(50% - 3.5px); }
    /* Smart guides and the distances to the nearest layers. */
    #board-marks .guide { background: #f2398f; }
    #board-marks .gap { background: #f2398f; }
    #board-marks .measure { padding: 1px 4px; border-radius: 3px; background: #f2398f; color: #fff; font: 600 10px/14px system-ui, sans-serif; white-space: nowrap; }
    /* After a drop or a nudge, the marks glide to where the layer settles. */
    #board-marks.gliding > .box, #board-marks.gliding > .handle, #board-marks.gliding > .label {
      transition: transform 220ms cubic-bezier(0.22, 1, 0.36, 1), width 220ms cubic-bezier(0.22, 1, 0.36, 1), height 220ms cubic-bezier(0.22, 1, 0.36, 1); }
    #board-marks .label { font: 11px system-ui, sans-serif; color: var(--quiet); white-space: nowrap; padding-bottom: 3px; pointer-events: auto; cursor: default; }
    /* The kind's icon, as Layers draws it (canvas.html .side svg). */
    #board-marks .label svg { width: 14px; height: 14px; margin-right: 4px; vertical-align: -3px; fill: none; stroke: currentColor; stroke-width: 1.3; stroke-linecap: round; stroke-linejoin: round; }
    #board-marks .label.chip { padding: 1px 6px; border-radius: 4px; background: var(--on); color: #fff; pointer-events: none; }
    /* The selection's size, centered under its box: the same size at any zoom. */
    #board-marks .size { padding: 1px 5px; border-radius: 4px; background: var(--on); color: #fff; font: 500 11px/16px system-ui, sans-serif;
      white-space: nowrap; font-variant-numeric: tabular-nums; pointer-events: none; }
    #board-marks .tip { padding: 2px 7px; border-radius: 4px; background: var(--panel); color: var(--text); border: 1px solid var(--line); font-size: 11px; white-space: nowrap; }
    #board-marks .editor { pointer-events: auto; outline: none; white-space: pre; cursor: text; -webkit-user-select: text; user-select: text; transform-origin: 0 0; }
    #board-note { position: fixed; left: 50%; top: 40%; transform: translate(-50%, -50%); max-width: 420px; padding: 14px 18px; border-radius: 10px;
      background: var(--panel); border: 1px solid var(--line); color: var(--text); font-size: 13px; line-height: 1.45; text-align: center; }
    /* The tool bar itself is toolbar.js's: one dark bar of tool groups. */
    #board-tools { position: fixed; z-index: 3; left: 50%; bottom: 16px; transform: translateX(-50%); }
    #board-tools[hidden] { display: none; }
    #sketch-convert .error { color: #d33; font-size: 12px; margin: 0 16px 10px; white-space: pre-wrap; }
    #sketch-convert { position: fixed; inset: 0; z-index: 10; display: grid; place-items: center; background: rgb(0 0 0 / 0.3); }
    #sketch-convert .dialog { width: min(560px, calc(100vw - 40px)); max-height: calc(100vh - 40px); overflow: auto; display: grid; gap: 12px; padding: 18px;
      border-radius: 12px; background: var(--panel); color: var(--text); border: 1px solid var(--line); box-shadow: 0 10px 40px rgb(0 0 0 / 0.25); }
    #sketch-convert h2 { margin: 0; font-size: 15px; }
    #sketch-convert label { display: grid; gap: 4px; font-size: 12px; color: var(--quiet); }
    #sketch-convert .prop { display: grid; grid-template-columns: auto 1fr 1fr; gap: 8px; align-items: center; font-size: 12px; }
    #sketch-convert .prop .value { color: var(--quiet); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    #sketch-convert iframe { width: 100%; height: 200px; border: 1px solid var(--line); border-radius: 8px; background: var(--ground); }
    #sketch-convert footer { display: flex; justify-content: flex-end; gap: 8px; }
  `;

  /* State */
  const params = () => new URLSearchParams(location.hash.slice(1));
  const streamId = () => params().get("stream") ?? "";
  // The sketch open when the Design tab was left: the app keeps the canvas's
  // address for each stream, so it opens again. Read now, before the canvas's
  // own script rewrites the address.
  let resume = params().get("sketch");
  let ownHash = null; // the address sayOpen last wrote, until a hashchange comes
  /** Says in the address which sketch is open, or that none is. */
  function sayOpen(id) {
    const next = params();
    if ((next.get("sketch") ?? null) === id) return;
    if (id) next.set("sketch", id);
    else next.delete("sketch");
    history.replaceState(history.state, "", `#${next}`);
    ownHash = location.hash;
  }
  let sketches = [];
  let listFailed = "";
  let openId = null; // the sketch on the board
  let opening = 0; // counts each board shown, so an answer for an earlier one is dropped
  let board = null; // its SketchBoard, as the core last said
  let items = []; // board.flatten(...)
  let boxes = {}; // from the helper, on the board
  let fonts = {};
  let origin = { x: 0, y: 0 };
  let pageSize = { w: 0, h: 0 };
  let pageState = "none"; // none | loading | ready | missing
  let pageUrl = null;
  let tool = "move";
  let spacing = false;
  let selected = [];
  let hovered = null;
  let editing = null; // { id, element, before, fresh }
  let gesture = null; // what the pointer is doing, for paint()
  let drawShift = null; // while drawing: told of Shift going down or up, from the board's key handling
  let pending = []; // layers drawn, until the page shows them: { id, box, kind }
  let error = "";
  const view = { x: 0, y: 0, zoom: 1, placed: false };

  const byId = (id) => items.find((item) => item.id === id) ?? null;
  const sketch = () => sketches.find((each) => each.id === openId) ?? board?.sketch ?? null;
  const isOpen = () => openId !== null;

  /* Talking to the app */
  async function ask(body) {
    const answer = await fetch("/sketches", {
      method: "POST",
      headers: { ...HEADERS, "Content-Type": "application/json" },
      body: JSON.stringify({ streamId: streamId(), ...body }),
    });
    const text = await answer.text();
    if (!answer.ok) throw new Error(text || `The app answered ${answer.status}.`);
    return text ? JSON.parse(text) : null;
  }
  const showError = (caught) => {
    error = caught instanceof Error ? caught.message : String(caught);
    drawActions();
  };

  /* Markup */
  const el = (tag, props = {}, ...children) => {
    const element = Object.assign(document.createElement(tag), props);
    element.append(...children.filter((child) => child !== null && child !== undefined));
    return element;
  };
  /** A labelled control: the label's text above its field. */
  const field = (label, control) => el("label", {}, el("span", { textContent: label }), control);
  document.head.append(el("style", { textContent: css }));
  const $ = (id) => document.getElementById(id);

  const listToggle = el("button", { type: "button", className: "part-toggle", id: "sketches-toggle" });
  listToggle.setAttribute("aria-expanded", "true");
  listToggle.innerHTML = `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M3.5 2 6.5 5 3.5 8" /></svg>Sketches`;
  const addButton = el("button", { type: "button", className: "add", title: "Add a sketch", textContent: "+" });
  addButton.setAttribute("aria-label", "Add a sketch");
  const list = el("div", { className: "sketch-list" });
  const section = el("section", { className: "part", id: "sketches-section" }, el("header", {}, listToggle, addButton), list);
  section.setAttribute("aria-label", "Sketches");
  const layersPanel = $("layers");
  layersPanel?.querySelector('section[aria-label="Screens"]')?.after(section);

  const frame = el("iframe", { id: "board-page", name: "mergetray-board", title: "Sketch" });
  const world = el("div", { id: "board-world" }, frame);
  const marks = el("div", { id: "board-marks" });
  const boardEl = el("div", { id: "board", tabIndex: -1 }, world, marks);
  boardEl.hidden = true;
  const note = el("div", { id: "board-note", hidden: true });
  const toolbar = el("div", { id: "board-tools", hidden: true });
  const tools = window.createToolbar({ label: "Sketch tools", groups: TOOL_GROUPS, current: () => tool, pick: (next) => setTool(next) });
  toolbar.append(tools.element);
  // What only a sketch has, at the top of the normal properties panel: its
  // actions, and what a draft can't take. The fields below are the inspector's own.
  const actions = el("section", { id: "sketch-actions", hidden: true });
  actions.setAttribute("aria-label", "Sketch");
  const properties = $("properties");
  (properties?.querySelector("header") ?? properties?.firstChild)?.after(actions);
  ($("space") ?? document.body.firstChild)?.after(boardEl);
  document.body.append(note, toolbar);

  // The persistent marks: made once, moved every frame, hidden when unused.
  const mark = (className) => {
    const element = el("div", { className, hidden: true });
    marks.append(element);
    return element;
  };
  const hoverBox = mark("box hover");
  const unionBox = mark("box union");
  const marqueeBox = mark("box marquee");
  const intoBox = mark("box into");
  const intoChip = mark("label chip");
  const insertBar = mark("bar");
  const tip = mark("tip");
  const sizeBadge = mark("size");
  const selectionBoxes = Array.from({ length: MOST_SELECTED }, () => mark("box"));
  const handles = SIDES.map((side) => {
    const handle = mark("handle");
    handle.dataset.side = side;
    handle.style.cursor = `${side}-resize`;
    return handle;
  });
  const ghosts = Array.from({ length: 8 }, () => mark("box ghost"));
  const guideMarks = Array.from({ length: 4 }, () => mark("guide"));
  const gapMarks = Array.from({ length: 4 }, () => mark("gap"));
  const measureMarks = Array.from({ length: 4 }, () => mark("measure"));
  // Less motion for anyone who asks for it: no lifts, slides or glides.
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  let gliding = 0;
  /** Lets the marks glide to where a layer is settling, for a moment. */
  function glideMarks() {
    if (calm.matches) return;
    marks.classList.add("gliding");
    clearTimeout(gliding);
    gliding = setTimeout(() => marks.classList.remove("gliding"), 260);
  }
  let labels = [];
  let boxBackAt = 0; // when a drop has settled and the box comes back

  /* Painting: everything over the frame, from state, once a frame. */
  let painting = 0;
  const paintSoon = () => {
    if (!painting) painting = requestAnimationFrame(paint);
  };
  const put = (element, box, { size = true } = {}) => {
    if (!box) {
      element.hidden = true;
      return;
    }
    const at = B.toScreen(view, box);
    // Whole device pixels, so a moved mark never smears across two.
    const snap = (n) => Math.round(n * devicePixelRatio) / devicePixelRatio;
    element.hidden = false;
    element.style.transform = `translate(${snap(at.x)}px, ${snap(at.y)}px)`;
    if (size) {
      element.style.width = `${Math.max(1, snap(box.w * view.zoom))}px`;
      element.style.height = `${Math.max(1, snap(box.h * view.zoom))}px`;
    }
  };
  /** The box around the layers, as they are now. */
  const unionOf = (ids) => {
    const list = ids.map((id) => liveBox(id)).filter(Boolean);
    return list.length ? B.selectionBounds(list) : null;
  };
  /** A layer's box now, with the gesture's change on top. */
  const liveBox = (id) => {
    if (gesture?.boxes?.[id]) return gesture.boxes[id];
    return boxes[id] ?? pendingOf(id)?.box ?? null;
  };
  /** A layer drawn or pasted that the page hasn't rendered yet, by its stand-in's key or its id. */
  const pendingOf = (id) => pending.findLast((one) => one.key === id || (one.id && one.id === id)) ?? null;
  function paint() {
    painting = 0;
    world.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
    frame.style.transform = `translate(${origin.x}px, ${origin.y}px)`;
    // As big as the page says, or bigger while a layer grows past it, so nothing is cut off before it renders.
    const reach = B.boardFrameSize({ reported: pageSize, origin, boxes: Object.values(gesture?.boxes ?? {}), margin: 400 });
    frame.style.width = `${Math.max(1, reach.w)}px`;
    frame.style.height = `${Math.max(1, reach.h)}px`;
    boardEl.style.backgroundPosition = `${view.x}px ${view.y}px`;
    boardEl.style.backgroundSize = `${24 * view.zoom}px ${24 * view.zoom}px`;
    // While moving (and until the drop settles), no box or handles: the drop indicators stay.
    const moving = !SHOW_BOX_WHILE_MOVING && (gesture?.moving || performance.now() < boxBackAt);
    const shown = editing || moving ? [] : selected;
    const several = shown.length > 1;
    selectionBoxes.forEach((box, index) => {
      box.classList.toggle("also", several);
      put(box, shown[index] ? liveBox(shown[index]) : null);
    });
    const around = several ? unionOf(shown) : null;
    put(unionBox, around);
    put(marqueeBox, gesture?.marquee ?? null);
    // Layers lights the others selected too.
    if (rowsEl) for (const row of rowsEl.children) row.classList?.toggle("also", several && shown.includes(row.dataset.node));
    put(hoverBox, hovered && !selected.includes(hovered) && !gesture ? liveBox(hovered) : null);
    const one = shown.length === 1 && !gesture?.drawing ? (byId(shown[0]) ?? pendingOf(shown[0])) : null;
    const handleBox = one ? liveBox(one.id) : around && !gesture?.drawing ? around : null;
    handles.forEach((handle) => {
      const side = handle.dataset.side;
      const usable = handleBox && (several || (one.kind !== "instance" && (one.kind !== "text" || side === "e" || side === "w")));
      if (!usable) return put(handle, null);
      const x = side.includes("w") ? handleBox.x : side.includes("e") ? handleBox.x + handleBox.w : handleBox.x + handleBox.w / 2;
      const y = side.includes("n") ? handleBox.y : side.includes("s") ? handleBox.y + handleBox.h : handleBox.y + handleBox.h / 2;
      put(handle, { x, y }, { size: false });
    });
    // The size under the selection: it follows a move (the box itself is hidden then) and a resize.
    const sized = editing ? null : (handleBox ?? ((moving || gesture?.drawing) && selected.length ? unionOf(selected) : null));
    if (sized) {
      const text = B.sizeLabel(sized);
      if (sizeBadge.textContent !== text) sizeBadge.textContent = text;
      const at = B.toScreen(view, { x: sized.x + sized.w / 2, y: sized.y + sized.h });
      sizeBadge.hidden = false;
      // Centered on the box's middle, a little under its bottom edge.
      sizeBadge.style.transform = `translate(${Math.round(at.x)}px, ${Math.round(at.y + 6)}px) translateX(-50%)`;
    } else sizeBadge.hidden = true;
    const into = gesture?.into ? liveBox(gesture.into) : null;
    put(intoBox, into);
    if (into) {
      intoChip.textContent = `Into ${byId(gesture.into)?.name ?? "frame"}`;
      put(intoChip, { x: into.x, y: into.y - 22 / view.zoom }, { size: false });
    } else put(intoChip, null);
    put(insertBar, gesture?.bar ?? null);
    insertBar.classList.toggle("across", gesture?.bar?.across === true);
    insertBar.classList.toggle("down", gesture?.bar?.across === false);
    const line = 1 / view.zoom;
    guideMarks.forEach((guide, index) => {
      const each = gesture?.guides?.[index];
      if (!each) return put(guide, null);
      put(guide, each.axis === "x" ? { x: each.at - line / 2, y: each.from, w: line, h: each.to - each.from } : { x: each.from, y: each.at - line / 2, w: each.to - each.from, h: line });
    });
    gapMarks.forEach((gap, index) => {
      const each = gesture?.gaps?.[index];
      const measure = measureMarks[index];
      if (!each) {
        put(gap, null);
        return put(measure, null);
      }
      put(gap, each.axis === "x" ? { x: each.from, y: each.at - line / 2, w: each.to - each.from, h: line } : { x: each.at - line / 2, y: each.from, w: line, h: each.to - each.from });
      measure.textContent = each.label;
      const middle = (each.from + each.to) / 2;
      put(measure, each.axis === "x" ? { x: middle - 10 / view.zoom, y: each.at + 3 / view.zoom } : { x: each.at + 4 / view.zoom, y: middle - 7 / view.zoom }, { size: false });
    });
    if (gesture?.tip) {
      tip.textContent = gesture.tip;
      tip.hidden = false;
      tip.style.transform = `translate(${Math.round(gesture.pointer.x + 14)}px, ${Math.round(gesture.pointer.y + 16)}px)`;
    } else tip.hidden = true;
    // A dashed box only where nothing stands in (a copy from another sketch).
    const ghostBoxes = pending.filter((one) => one.ghost && !boxes[one.id]).map((one) => one.box);
    ghosts.forEach((ghost, index) => put(ghost, ghostBoxes[index] ?? null));
    // Top-level frames' names, above them.
    const tops = items.filter((item) => item.depth === 0 && item.kind === "frame");
    while (labels.length < tops.length) {
      const label = mark("label");
      labels.push(label);
    }
    labels.forEach((label, index) => {
      const item = tops[index];
      const box = item ? liveBox(item.id) : null;
      if (!box) return put(label, null);
      const icon = B.layerIcon({ kind: item.kind, layout: B.readStyle(item.classes).layout });
      if (label.dataset.shows !== `${icon} ${item.name}`) {
        label.dataset.shows = `${icon} ${item.name}`;
        label.replaceChildren(...(window.mergetrayLayerIcon ? [window.mergetrayLayerIcon(icon)] : []), item.name);
      }
      label.dataset.id = item.id;
      put(label, { x: box.x, y: box.y - 18 / view.zoom }, { size: false });
    });
    if (editing) placeEditor();
  }

  /* The board frame */
  function setNote(text) {
    note.hidden = !text || !isOpen();
    note.textContent = text ?? "";
  }
  async function loadPage() {
    if (!board) return;
    if (!board.renderable) {
      pageState = "none";
      frame.removeAttribute("src");
      return setNote("Sketches render in a Next.js App Router app with Tailwind CSS v4. This repository isn't one yet.");
    }
    const page = params().get("page");
    if (!page) {
      pageState = "none";
      return setNote("Start the stream's preview to draw here: a sketch renders through the app's dev server.");
    }
    let target;
    try {
      target = new URL(board.route, page);
    } catch {
      return setNote("The preview's address can't be read.");
    }
    // A dev server that refuses frames goes through the canvas's port, like the page does.
    try {
      const answer = await fetch(`/open?page=${encodeURIComponent(target.href)}`, { headers: HEADERS });
      const port = (await answer.text()).trim();
      if (answer.ok && port) target.port = port;
    } catch {
      // Loaded directly.
    }
    if (pageUrl === target.href && pageState !== "missing") return;
    pageUrl = target.href;
    pageState = "loading";
    setNote("");
    frame.src = target.href;
  }
  // The layers selected, as the canvas has them: what the inspector's next edit may change.
  window.mergetraySketchSelection = () => [...selected];
  addEventListener("message", ({ source, data }) => {
    if (source !== frame.contentWindow || data?.board !== true || data.key !== KEY) return;
    // The helper shares the board's page with its scripts: only what the inspector
    // asked for, on the layers selected then, is written (canvas.html checks it).
    if (data.type === "step") return takeStep(window.mergetrayCanvas?.checkStep?.(data.edit, data.changes ?? []) ?? []);
    if (data.type === "board-selected") {
      // Text being typed is the selection: the page, which hasn't caught up (a new text not
      // rendered yet, or hidden under the editor), doesn't end the typing.
      if (editing) return;
      // A move from Layers rendering: the page's "nothing selected" meanwhile isn't a choice.
      if (keeping && !data.node && performance.now() < keeping.until) return;
      // A layer we selected that the page hasn't rendered yet stays selected.
      if (!data.node && selected.length && pendingOf(selected[0])) return;
      if ((data.node ?? null) !== (selected[0] ?? null)) select(data.node ?? null, false, { fromBoard: true });
      return;
    }
    if (data.type === "mark" && data.mark === "over") {
      hovered = data.box?.node ?? null;
      return paintSoon();
    }
    if (data.type === "board-fonts") return addPageFonts(data.faces);
    if (data.type !== "board") return;
    if (data.missing) {
      pageState = "missing";
      boxes = {};
      setNote(
        "The dev server isn't showing this sketch yet. It picks up the new route on its own; if it doesn't, restart the stream's preview.",
      );
      return paintSoon();
    }
    pageState = "ready";
    setNote("");
    origin = data.origin;
    pageSize = data.size;
    boxes = {};
    fonts = {};
    for (const [id, node] of Object.entries(data.nodes)) {
      boxes[id] = { x: node.x, y: node.y, w: node.w, h: node.h, inner: node.inner ?? null, gap: node.gap ?? 0, layout: node.layout ?? null };
      if (node.font) fonts[id] = node.font;
    }
    pending = pending.filter((one) => !one.id || !boxes[one.id]);
    // The page has rendered: a slot move's boxes are the real ones again.
    slotting = false;
    items = B.flatten(board?.drafts ?? [], boxes);
    // The layers kept through a move in Layers have rendered where they went: selected there again.
    if (keeping?.written && keeping.ids.every((id) => boxes[id])) {
      const { ids } = keeping;
      keeping = null;
      selected = ids;
      toPage({ type: "board-select", node: ids[0], nodes: ids });
      drawActions();
    }
    if (editing?.waiting && boxes[editing.id]) startEditing(editing.id, editing.selectAll, editing.fresh);
    else if (editor && editing && boxes[editing.id]) styleEditor(fonts[editing.id] ?? {}, boxes[editing.id]);
    paintSoon();
  });
  const toPage = (message) => frame.contentWindow?.postMessage({ canvas: true, ...message }, pageUrl ? new URL(pageUrl).origin : "*");

  /* Model */
  function setBoard(next) {
    board = next;
    items = B.flatten(board?.drafts ?? [], boxes);
    selected = selected.filter((id) => byId(id) || pendingOf(id));
    if (backgroundWaiting === null) showBackground(board?.background ?? null);
    drawActions();
    paintSoon();
    // Someone (an agent, an editor) added layers without ids: give them some, so they can be picked.
    if (board?.unstamped > 0 && !stamping) {
      stamping = true;
      const at = opening;
      ask({ ask: "stamp", sketchId: openId })
        .then((outcome) => at === opening && outcome?.board && setBoard(outcome.board))
        .catch(showError)
        .finally(() => (stamping = false));
    }
  }
  let stamping = false;

  /* The board's background: canvas chrome kept in board.json, not the drafts. */
  let backgroundWaiting = null; // a color chosen, until it's written
  let backgroundTimer = 0;
  let canvasSection = null;
  function showBackground(color) {
    const none = !color || color === "transparent" || /rgba\([^)]*,\s*0\)$/.test(color);
    if (none) {
      boardEl.style.removeProperty("--board-ground");
      boardEl.style.removeProperty("--board-dot");
    } else {
      boardEl.style.setProperty("--board-ground", color);
      boardEl.style.setProperty("--board-dot", B.dotColor(color));
    }
  }
  function chooseBackground(color) {
    const none = !color || color === "transparent" || /rgba\([^)]*,\s*0\)$/.test(color);
    backgroundWaiting = none ? "" : color;
    showBackground(none ? null : color);
    clearTimeout(backgroundTimer);
    // A drag in the picker writes once it rests.
    backgroundTimer = setTimeout(writeBackground, 300);
  }
  async function writeBackground() {
    clearTimeout(backgroundTimer);
    if (backgroundWaiting === null) return null;
    const chosen = backgroundWaiting;
    const at = opening;
    const written = await write([{ type: "set_background", color: chosen || null }]);
    if (backgroundWaiting === chosen) {
      backgroundWaiting = null;
      // Not saved: the board shows the color it has again.
      if (written === null && at === opening) {
        showBackground(board?.background ?? null);
        drawActions();
      }
    }
    return written;
  }
  /**
   * Changes still resting (the board's color, the inspector's, a nudge) are written now,
   * while the sketch they were made on is the open one: a timer that fired later would
   * write them to whichever sketch is open then.
   */
  function flushResting() {
    const written = [writeBackground(), flushSteps(), writeNudge()];
    // Started against this sketch; another one's board shows its own color.
    backgroundWaiting = null;
    return Promise.all(written);
  }
  // Where a layer on the board was last asked to go, until that write is answered: a nudge
  // or drag made meanwhile starts from there, not from the board the core last sent.
  const placedAt = new Map(); // `${sketch} ${layer}` -> { x, y }
  /** A layer on the board's place, counting a move still being written. */
  function placedDraft(id) {
    return placedAt.get(`${openId} ${id}`) ?? board?.drafts.find((each) => each.id === id);
  }
  /** One gesture's ops, written by the core; the page catches up on its own. */
  async function write(ops, { standIns = [] } = {}) {
    if (!ops.length || !openId) return null;
    const placing = ops
      .filter((op) => op.type === "place")
      .map((op) => {
        const key = `${openId} ${op.node}`;
        const mark = { x: op.x, y: op.y };
        placedAt.set(key, mark);
        return [key, mark];
      });
    try {
      return await writeNow(ops, standIns);
    } finally {
      for (const [key, mark] of placing) if (placedAt.get(key) === mark) placedAt.delete(key);
    }
  }
  async function writeNow(ops, standIns) {
    error = "";
    // Said before the write: the dev server can render it before the app answers,
    // and the preview has to stay until that render, not come off at the answer.
    toPage({ type: "board-settle" });
    const before = JSON.stringify(board?.drafts ?? null);
    const at = opening;
    const writing = openId;
    try {
      const outcome = await ask({ ask: "edit", sketchId: writing, ops });
      // Another sketch is on the board now: this answer is about one that isn't.
      if (at !== opening) return null;
      const created = outcome?.created ?? [];
      // Each stand-in learns its layer's id: it goes once the real one renders.
      standIns.forEach((key, index) => {
        const id = created[index];
        const entry = pendingOf(key);
        if (!id || !entry) return;
        entry.id = id;
        toPage({ type: "board-standin-id", key, id });
        selected = selected.map((each) => (each === key ? id : each));
      });
      setBoard(outcome.board);
      // Nothing changed (dropped back in its own slot): no render is coming, so the preview goes now.
      if (JSON.stringify(outcome.board?.drafts ?? null) === before) toPage({ type: "board-clear" });
      return created;
    } catch (caught) {
      // Back as it was: the previews and stand-ins go, and why it didn't work shows.
      // `failed`: what the inspector put on the page (text too) comes off as well.
      toPage({ type: "board-clear", failed: true });
      if (standIns.length) {
        toPage({ type: "board-standin-drop", keys: standIns });
        pending = pending.filter((one) => !standIns.includes(one.key));
        selected = selected.filter((id) => !standIns.includes(id));
      }
      if (at !== opening) {
        // Closed (not replaced by another sketch) while this was writing, such as text
        // being typed when a screen row was clicked: the board's banner is gone, so the
        // Sketches list says it didn't save.
        if (!openId) {
          const name = sketches.find((one) => one.id === writing)?.name;
          const message = caught instanceof Error ? caught.message : String(caught);
          listFailed = `${name ? `“${name}”: ` : ""}your last change wasn't saved. ${message}`;
          drawList();
        }
        return null;
      }
      showError(caught);
      paintSoon();
      return null;
    }
  }
  async function stepSketch(way) {
    if (!openId) return;
    const at = opening;
    // A change still resting (a nudge, the inspector's, the board's color) is the latest
    // one: written first, so undo takes back that and not the gesture before it.
    await flushResting();
    if (at !== opening || !openId) return;
    toPage({ type: "board-settle" });
    try {
      const outcome = await ask({ ask: "undo", sketchId: openId, redo: way === "redo" });
      if (at === opening) setBoard(outcome.board);
    } catch (caught) {
      if (at === opening) showError(caught);
    }
  }

  /* Sketches */
  async function readSketches() {
    if (!streamId() || !KEY) return;
    try {
      sketches = (await ask({ ask: "list" })) ?? [];
      listFailed = "";
    } catch (caught) {
      sketches = [];
      listFailed = caught instanceof Error ? caught.message : String(caught);
    }
    drawList();
    // Back where it was left, when that sketch is still open in this stream.
    const back = resume;
    resume = null;
    if (back && !isOpen() && sketches.some((each) => each.id === back && each.openInStreamId === streamId())) await openSketch(back);
  }
  let renaming = null;
  let dragging = null;
  function drawList() {
    const rows = sketches.map((each) => {
      const row = el("div", { className: "sketch-row", draggable: renaming !== each.id });
      row.dataset.id = each.id;
      row.setAttribute("aria-current", String(each.id === openId));
      if (renaming === each.id) {
        const input = el("input", { value: each.name, "aria-label": "Sketch name" });
        const done = async (keep) => {
          if (renaming !== each.id) return;
          renaming = null;
          if (keep && input.value.trim() && input.value.trim() !== each.name) {
            try {
              sketches = (await ask({ ask: "rename", sketchId: each.id, name: input.value })).sketches;
            } catch (caught) {
              listFailed = String(caught.message ?? caught);
            }
          }
          drawList();
        };
        input.addEventListener("keydown", (event) => {
          event.stopPropagation();
          if (event.key === "Enter") done(true);
          if (event.key === "Escape") done(false);
        });
        input.addEventListener("blur", () => done(true));
        row.append(input);
        queueMicrotask(() => {
          input.focus();
          input.select();
        });
        return row;
      }
      const elsewhere = each.openInStreamId && each.openInStreamId !== streamId() ? el("span", { className: "elsewhere", textContent: `open in ${each.openIn}` }) : null;
      const open = el("button", { type: "button", className: "open", title: each.madeIn ? `Made in ${each.madeIn}` : "" }, each.name, elsewhere);
      open.addEventListener("click", () => openSketch(each.id));
      open.addEventListener("dblclick", () => {
        renaming = each.id;
        drawList();
      });
      const remove = el("button", { type: "button", className: "remove", title: "Delete sketch", textContent: "×" });
      remove.setAttribute("aria-label", `Delete ${each.name}`);
      remove.addEventListener("click", async () => {
        if (!confirm(`Delete “${each.name}” and its drafts? This can't be undone.`)) return;
        try {
          sketches = (await ask({ ask: "delete", sketchId: each.id })).sketches;
          if (openId === each.id) show(false);
        } catch (caught) {
          listFailed = String(caught.message ?? caught);
        }
        drawList();
      });
      row.addEventListener("dragstart", () => (dragging = each.id));
      row.addEventListener("dragover", (event) => {
        if (!dragging || dragging === each.id) return;
        event.preventDefault();
        const after = event.offsetY > row.offsetHeight / 2;
        row.classList.toggle("drop-after", after);
        row.classList.toggle("drop-before", !after);
      });
      row.addEventListener("dragleave", () => row.classList.remove("drop-after", "drop-before"));
      row.addEventListener("drop", async (event) => {
        event.preventDefault();
        const after = row.classList.contains("drop-after");
        row.classList.remove("drop-after", "drop-before");
        const order = sketches.map((one) => one.id).filter((id) => id !== dragging);
        order.splice(order.indexOf(each.id) + (after ? 1 : 0), 0, dragging);
        dragging = null;
        try {
          sketches = (await ask({ ask: "reorder", sketchIds: order })).sketches;
        } catch (caught) {
          listFailed = String(caught.message ?? caught);
        }
        drawList();
      });
      row.append(open, remove);
      return row;
    });
    const empty = !KEY
      ? "Sketches need the desktop app."
      : !streamId()
        ? "Open a stream to sketch in."
        : listFailed || (rows.length ? "" : "No sketches yet. Add one with +.");
    list.replaceChildren(...rows, ...(empty ? [el("p", { className: "none", textContent: empty })] : []));
    addButton.disabled = !KEY || !streamId();
  }
  addButton.addEventListener("click", async () => {
    try {
      const outcome = await ask({ ask: "create", name: `Sketch ${sketches.length + 1}` });
      sketches = outcome.sketches;
      drawList();
      if (outcome.sketchId) await openSketch(outcome.sketchId);
    } catch (caught) {
      listFailed = String(caught.message ?? caught);
      drawList();
    }
  });
  listToggle.addEventListener("click", () => {
    const shown = list.hidden;
    list.hidden = !shown;
    listToggle.setAttribute("aria-expanded", String(shown));
  });

  async function openSketch(id) {
    const each = sketches.find((one) => one.id === id);
    try {
      // Open it here first when another stream (or none) has it.
      if (each?.openInStreamId !== streamId()) {
        const elsewhere = each?.openInStreamId ? `“${each.name}” is open in ${each.openIn}. Open it here? Its changes there are saved first.` : null;
        if (elsewhere && !confirm(elsewhere)) return;
        sketches = (await ask({ ask: "open", sketchId: id })).sketches;
      }
      // Text being typed, and changes still resting, go to their own sketch before another one opens.
      await finishEditing();
      await flushResting();
      // The sketch on the board stays the one everything goes to until the other's board is read.
      const next = await ask({ ask: "board", sketchId: id });
      // Anything made while that was read is written to this sketch too, before it changes.
      finishEditing();
      flushResting();
      opening += 1;
      openId = id;
      selected = [];
      boxes = {};
      pending = [];
      pageUrl = null;
      listFailed = "";
      setBoard(next);
      show(true);
      sayOpen(id);
      await loadPage();
    } catch (caught) {
      listFailed = String(caught.message ?? caught);
    }
    drawList();
  }

  function show(on) {
    if (!on) {
      finishEditing();
      flushResting();
      opening += 1;
      openId = null;
      board = null;
      items = [];
      frame.removeAttribute("src");
      pageUrl = null;
      sayOpen(null);
    }
    document.body.classList.toggle("sketching", on);
    boardEl.hidden = !on;
    toolbar.hidden = !on;
    actions.hidden = !on;
    // The normal inspector and Layers show the board's layers while it's open.
    window.mergetrayCanvas?.useBoard(on ? frame : null);
    if (!on) note.hidden = true;
    if (on && !view.placed) {
      Object.assign(view, { x: (layersPanel?.offsetWidth ?? 0) + 80, y: 120, placed: true });
    }
    drawList();
    drawTools();
    paintSoon();
    if (on) boardEl.focus();
  }
  // A screen, a component or a token page goes back to the page; the canvas does the rest.
  layersPanel?.addEventListener(
    "click",
    (event) => {
      if (isOpen() && event.target.closest?.("button[data-route], button[data-component], button[data-token]")) show(false);
    },
    true,
  );
  addEventListener("hashchange", () => {
    // The address `sayOpen` just wrote, which some engines report as a change: nothing to read again.
    const own = location.hash === ownHash;
    ownHash = null;
    if (own) return;
    readSketches();
    if (isOpen()) loadPage();
  });

  /* Tools */
  function drawTools() {
    boardEl.className = [
      tool === "hand" && "hand",
      spacing && "spacing",
      DRAWN.has(tool) && "drawing",
      tool === "text" && "texting",
    ]
      .filter(Boolean)
      .join(" ");
    tools.update();
  }
  function setTool(next) {
    finishEditing();
    tool = next;
    drawTools();
    boardEl.focus();
  }

  /* Layers: the normal list, showing the board's rows; dragging rows moves their layers. */
  // With the pointer, not the web view's drag and drop. The row lifts and follows the pointer;
  // the others slide apart (the `translate` property, on top of the `transform` the canvas
  // places them with) to open a gap where it'll land, as deep as it'll be; let go, it glides
  // into the gap and settles once the move renders. The arithmetic is board.js's (rowDropAt).
  const rowsEl = $("rows");
  const treeEl = $("tree");
  let rowDrag = null; // a press on a row, then the drag it becomes
  // What's selected, by layer id, while a layer moved in Layers renders in its new place.
  let keeping = null; // { ids, until, written }
  let rowDragged = false; // the click that ends a drag doesn't select
  const GLIDE_MS = 190;
  const rowOf = (node) => rowsEl?.querySelector(`.row[data-node="${CSS.escape(node)}"]`) ?? null;
  /** The rows on screen, each at its place in the list as the canvas placed it (not as it's slid). */
  function readRows(height) {
    const list = rowsEl.getBoundingClientRect();
    return [...rowsEl.querySelectorAll(".row[data-node]")]
      .map((row) => {
        const placed = /translateY\(([-\d.]+)px\)/.exec(row.style.transform);
        const at = placed ? Math.round(Number(placed[1]) / height) : Math.round((row.getBoundingClientRect().top - list.top) / height);
        const indent = (row.querySelector(".in")?.getBoundingClientRect().right ?? list.left) - list.left;
        return { node: row.dataset.node, at, depth: byId(row.dataset.node)?.depth ?? 0, open: row.getAttribute("aria-expanded") === "true", indent, element: row };
      })
      .sort((one, other) => one.at - other.at);
  }
  // Shift- or ⌘-click a row: that layer joins the selection, or leaves it.
  rowsEl?.addEventListener(
    "click",
    (event) => {
      const row = event.target.closest?.(".row");
      if (rowDragged) {
        event.preventDefault();
        event.stopImmediatePropagation();
        return;
      }
      if (!isOpen() || !row?.dataset.node || !(event.shiftKey || event.metaKey) || event.target.closest(".acts, .turn")) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      select(row.dataset.node, true);
    },
    true,
  );
  rowsEl?.addEventListener("pointerdown", (event) => {
    const row = event.target.closest?.(".row");
    if (!isOpen() || rowDrag?.moved || event.button !== 0 || !row?.dataset.node || event.shiftKey || event.metaKey || event.target.closest(".acts, .turn")) return;
    rowDrag = { id: row.dataset.node, x: event.clientX, y: event.clientY, moved: false };
  });
  /** The press becomes a drag: the row (with the others selected, as a stack) lifts. */
  function liftRows(drag) {
    const height = rowOf(drag.id)?.getBoundingClientRect().height || 32;
    const moving = selected.includes(drag.id) && selected.length > 1 ? B.outermost(items, selected).filter((id) => byId(id)) : [drag.id];
    const dragged = B.within(items, moving);
    const rows = readRows(height);
    const held = rows.find((row) => row.node === drag.id);
    const origin = rowOf(drag.id);
    if (!held || !origin) return false;
    const before = rows.filter((row) => dragged.has(row.node) && row.at < held.at).length;
    const gap = { at: held.at - before, depth: held.depth };
    const still = calm.matches;
    const box = origin.getBoundingClientRect();
    const ghost = origin.cloneNode(true);
    ghost.removeAttribute("id");
    ghost.className = `row row-ghost${moving.length > 1 ? " stack" : ""}${still ? " calm" : ""}`;
    Object.assign(ghost.style, { transform: "none", translate: "0px 0px", left: `${box.left}px`, top: `${box.top}px`, width: `${box.width}px`, height: `${box.height}px` });
    if (moving.length > 1) ghost.append(el("span", { className: "count", textContent: String(moving.length) }));
    document.body.append(ghost);
    for (const row of rows) if (dragged.has(row.node)) row.element.classList.add("row-held");
    rowsEl.classList.add("rows-dragging");
    rowsEl.classList.toggle("calm", still);
    const gapEl = el("div", { className: "row-gap" });
    rowsEl.append(gapEl);
    Object.assign(drag, { moved: true, moving, dragged, height, gap, origin: gap, depth: held.depth, ghost, gapEl, box, drop: null, outside: false, pointer: { x: drag.x, y: drag.y }, step: Number.parseFloat(getComputedStyle(rowsEl).getPropertyValue("--step")) || 14 });
    showRows(drag);
    scrollWhileNear(drag);
    return true;
  }
  /** The others slid to open the gap, the gap at its depth, a frame being dropped into lit. */
  function showRows(drag) {
    const rows = readRows(drag.height);
    const offsets = B.rowOffsets(rows, drag.dragged, drag.gap.at);
    for (const row of rows) {
      if (drag.dragged.has(row.node)) {
        row.element.classList.add("row-held");
        continue;
      }
      const by = offsets[row.node] ?? 0;
      row.element.style.translate = by ? `0px ${by * drag.height}px` : "";
      row.element.classList.toggle("drop-into", drag.drop?.zone === "into" && drag.drop.target === row.node);
    }
    drag.gapEl.style.transform = `translateY(${drag.gap.at * drag.height}px)`;
    drag.gapEl.style.setProperty("--gap-indent", `${drag.gap.depth * drag.step}px`);
  }
  /** Where the pointer says the rows go now. */
  function followRows(drag, { clientX, clientY }) {
    drag.pointer = { x: clientX, y: clientY };
    drag.ghost.style.translate = `${clientX - drag.x}px ${clientY - drag.y}px`;
    const tree = treeEl?.getBoundingClientRect();
    // Taken well outside the list: let go there, it goes back.
    drag.outside = Boolean(tree && tree.width > 0 && (clientX < tree.left - 32 || clientX > tree.right + 32 || clientY < tree.top - 32 || clientY > tree.bottom + 32));
    const list = rowsEl.getBoundingClientRect();
    const rows = readRows(drag.height);
    const y = (clientY - list.top) / drag.height;
    let found = drag.outside ? null : B.rowDropAt({ rows, items, moving: drag.moving, dragged: drag.dragged, gap: drag.gap, y, x: clientX - list.left, step: drag.step });
    if (found === null && !drag.outside) {
      // Over the rows, where nothing would change: back to where it came from. Past them: as it was.
      const kept = rows.filter((row) => !drag.dragged.has(row.node));
      const over = kept.length && y >= 0 && y < kept.length + 1;
      if (!over) found = "same";
    }
    if (found === "same") return;
    if (found) {
      drag.drop = found;
      drag.gap = found.gap;
    } else {
      drag.drop = null;
      drag.gap = drag.origin;
    }
    expandSoon(drag);
    showRows(drag);
  }
  /** A closed frame held over for a moment opens, so the layer can go in among its layers. */
  function expandSoon(drag) {
    const frame = drag.drop?.zone === "into" ? drag.drop.target : null;
    if (frame === drag.expanding) return;
    clearTimeout(drag.expandTimer);
    drag.expanding = frame;
    if (!frame || rowOf(frame)?.getAttribute("aria-expanded") !== "false") return;
    drag.expandTimer = setTimeout(() => {
      if (rowDrag !== drag || drag.expanding !== frame) return;
      rowOf(frame)?.querySelector(".turn")?.click();
      // Its layers come in as the tree redraws: the rows slide for them then.
      setTimeout(() => rowDrag === drag && followRows(drag, { clientX: drag.pointer.x, clientY: drag.pointer.y }), 180);
    }, 500);
  }
  /** Near the list's top or bottom edge it scrolls, faster nearer the edge, while the pointer waits there. */
  function scrollWhileNear(drag) {
    const tick = () => {
      if (rowDrag !== drag) return;
      const tree = treeEl?.getBoundingClientRect();
      if (tree && tree.height > 0) {
        const edge = 28;
        const up = tree.top + edge - drag.pointer.y;
        const down = drag.pointer.y - (tree.bottom - edge);
        const by = up > 0 ? -Math.min(1, up / edge) * 12 : down > 0 ? Math.min(1, down / edge) * 12 : 0;
        if (by) {
          const was = treeEl.scrollTop;
          treeEl.scrollTop += by;
          if (treeEl.scrollTop !== was) followRows(drag, { clientX: drag.pointer.x, clientY: drag.pointer.y });
        }
      }
      drag.scrolling = requestAnimationFrame(tick);
    };
    drag.scrolling = requestAnimationFrame(tick);
  }
  /** Everything the drag put on the list comes off. `instantly`: no slide back (the move has rendered). */
  function clearRows(drag, instantly) {
    if (instantly) rowsEl.classList.add("rows-settle");
    for (const row of rowsEl.querySelectorAll(".row")) {
      row.style.translate = "";
      row.classList.remove("row-held", "drop-into");
    }
    drag.gapEl.remove();
    const done = () => rowsEl.classList.remove("rows-dragging", "rows-settle", "calm");
    if (instantly) requestAnimationFrame(done);
    else setTimeout(done, calm.matches ? 0 : GLIDE_MS);
  }
  /** Back where it came from: the rows slide back, and the row glides home. */
  function cancelRows(drag) {
    if (rowDrag === drag) rowDrag = null;
    cancelAnimationFrame(drag.scrolling);
    clearTimeout(drag.expandTimer);
    drag.ghost.classList.add("gliding");
    drag.ghost.style.translate = "0px 0px";
    for (const row of rowsEl.querySelectorAll(".row")) if (!drag.dragged.has(row.dataset.node)) row.style.translate = "";
    drag.gapEl.remove();
    setTimeout(() => {
      drag.ghost.remove();
      for (const row of rowsEl.querySelectorAll(".row-held")) row.classList.remove("row-held");
      rowsEl.classList.remove("rows-dragging", "calm");
    }, calm.matches ? 0 : GLIDE_MS);
  }
  /** Let go over a place: it glides into the gap, is written, and settles once the move renders. */
  function dropRows(drag) {
    rowDrag = null;
    cancelAnimationFrame(drag.scrolling);
    clearTimeout(drag.expandTimer);
    const ops = drag.drop.ops
      .map(({ node, parent, index }) => {
        const item = byId(node);
        return item ? layerOp(item, { parent, index }) : null;
      })
      .filter(Boolean);
    const list = rowsEl.getBoundingClientRect();
    drag.ghost.classList.add("gliding");
    drag.ghost.style.translate = `${(drag.gap.depth - drag.depth) * drag.step}px ${list.top + drag.gap.at * drag.height - drag.box.top}px`;
    // The moved layers stay selected (with the others selected), by their ids: their elements
    // can be made again, after the old ones go, as the move renders.
    if (!drag.moving.every((id) => selected.includes(id))) select(drag.id);
    const kept = { ids: [...selected], until: performance.now() + 4000, written: false };
    keeping = kept;
    let settled = false;
    const settle = (failed = false) => {
      if (settled) return;
      settled = true;
      watching.disconnect();
      clearTimeout(fallback);
      if (failed) return cancelRows(drag);
      clearRows(drag, true);
      drag.ghost.remove();
      // Its selected highlight, once, where it landed.
      for (const id of drag.moving) {
        const row = rowOf(id);
        row?.classList.add("row-landed");
        setTimeout(() => row?.classList.remove("row-landed"), 800);
      }
    };
    // The canvas placing the rows again is the move rendered: the slides come off in that same frame.
    const watching = new MutationObserver(() => settle());
    watching.observe(rowsEl, { childList: true, subtree: true, attributes: true, attributeFilter: ["style"] });
    const fallback = setTimeout(() => settle(), 3000);
    write(ops).then((done) => {
      if (done === null) settle(true);
      if (keeping !== kept) return;
      // Refused: nothing moves. Written: the next render has it where it went.
      if (done === null) keeping = null;
      else kept.written = true;
    });
  }
  addEventListener("pointermove", (event) => {
    if (!rowDrag) return;
    // The button came up outside the web view, so no `pointerup` came: the drag is over.
    if (event.buttons === 0) return endRowDrag(event);
    if (!rowDrag.moved) {
      if (Math.hypot(event.clientX - rowDrag.x, event.clientY - rowDrag.y) < 4) return;
      if (!liftRows(rowDrag)) {
        rowDrag = null;
        return;
      }
    }
    followRows(rowDrag, event);
  });
  const endRowDrag = (event) => {
    const drag = rowDrag;
    if (!drag) return;
    if (!drag.moved) {
      rowDrag = null;
      return;
    }
    rowDragged = true;
    setTimeout(() => (rowDragged = false), 0);
    if (event.type !== "pointerup" || drag.outside || !drag.drop) return cancelRows(drag);
    dropRows(drag);
  };
  addEventListener("pointerup", endRowDrag);
  addEventListener("pointercancel", endRowDrag);
  addEventListener(
    "keydown",
    (event) => {
      if (!isOpen()) return;
      // Esc while dragging: it goes back.
      if (rowDrag?.moved && event.key === "Escape") {
        event.preventDefault();
        event.stopImmediatePropagation();
        return cancelRows(rowDrag);
      }
      // ⌥↑ and ⌥↓: the selected layers up or down Layers (forward or back), the rows sliding as it redraws.
      if (event.altKey && !event.metaKey && !event.ctrlKey && (event.key === "ArrowUp" || event.key === "ArrowDown") && selected.length && !editing) {
        if (event.target.closest?.("input, textarea, select")) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        const written = restackSelection(event.key === "ArrowUp" ? "forward" : "backward");
        if (!written) return;
        const kept = { ids: [...selected], until: performance.now() + 4000, written: false };
        keeping = kept;
        written.then((done) => {
          if (keeping !== kept) return;
          if (done === null) keeping = null;
          else kept.written = true;
        });
      }
    },
    true,
  );
  /** The move for a layer dropped in Layers: into a frame or onto the board, stacked at `index`. */
  function layerOp(moving, { parent, index }) {
    const box = boxes[moving.id];
    if (!parent) {
      // On the board already: it keeps its place; out of a frame: where it shows now.
      const at = moving.parent ? box : placedDraft(moving.id);
      return { type: "move", node: moving.id, parent: null, index, x: Math.round(at?.x ?? 0), y: Math.round(at?.y ?? 0) };
    }
    const at = box && boxes[parent] ? B.clampInto(box, boxes[parent]) : { x: 0, y: 0 };
    return { type: "move", node: moving.id, parent, index, x: at.x, y: at.y };
  }

  function select(id, adding = false, { fromBoard = false } = {}) {
    keeping = null;
    finishEditing();
    flushSteps();
    if (id === null) selected = [];
    else if (adding) selected = selected.includes(id) ? selected.filter((each) => each !== id) : [...selected, id].slice(0, MOST_SELECTED);
    else selected = [id];
    error = "";
    unsupported = [];
    // The normal inspector and Layers show the first selected layer.
    if (!fromBoard) toPage({ type: "board-select", node: selected[0] ?? null, nodes: selected });
    drawActions();
    paintSoon();
  }

  /** Moves a layer to `x`, `y`: on the board, or offset in its free frame. */
  function placeOps(item, x, y) {
    if (!item.parent) return [{ type: "place", node: item.id, x: Math.round(x), y: Math.round(y) }];
    const parent = byId(item.parent);
    if (B.readStyle(parent?.classes ?? []).layout) return [];
    return [{ type: "set_classes", node: item.id, add: [`left-[${Math.round(x)}px]`, `top-[${Math.round(y)}px]`], remove: [] }];
  }

  /* The inspector's changes: the normal inspector's CSS, written as the draft's classes. */
  let steps = new Map(); // node: { prop: value }, until the inspector rests
  let stepTimer = 0;
  let unsupported = [];
  const REST = 300; // ms, so sliding a value writes once
  function takeStep(changes) {
    const touched = new Set();
    for (const { node, name, after } of changes) {
      if (!node) continue;
      touched.add(node);
      if (editor && editing?.id === node && EDITOR_STYLE.has(name)) {
        if (after) editor.style.setProperty(name, name === "font-family" ? editorFamily(after) : after);
        else editor.style.removeProperty(name);
      }
      const now = steps.get(node) ?? {};
      now[name] = after ?? null;
      steps.set(node, now);
    }
    // A stroke edited on several layers: one that had none gets the rest of one too (board.js
    // strokeFill), shown at once and written with the edit, so the preview and the write agree.
    const selection = selected.map(byId).filter(Boolean);
    const shown = [];
    for (const node of touched) {
      const item = byId(node);
      const now = steps.get(node);
      if (!item || !now) continue;
      const added = Object.entries(B.strokeFill(item, now, selection)).filter(([name]) => !(name in now));
      if (!added.length) continue;
      Object.assign(now, Object.fromEntries(added));
      shown.push({ id: node, style: Object.fromEntries(added) });
    }
    if (shown.length) toPage({ type: "board-preview", layers: shown });
    clearTimeout(stepTimer);
    stepTimer = setTimeout(flushSteps, REST);
  }
  function flushSteps() {
    clearTimeout(stepTimer);
    if (!steps.size) return null;
    const taken = steps;
    steps = new Map();
    const ops = [];
    const refused = new Set();
    for (const [node, changes] of taken) {
      const item = byId(node);
      if (!item) continue;
      const { add, remove, text, unsupported: none } = B.cssOps(item.classes, changes);
      for (const name of none) refused.add(name);
      if (add.length || remove.length) ops.push({ type: "set_classes", node, add, remove });
      if (text !== null && text !== item.text) ops.push({ type: "set_text", node, text });
      // A frame leaving auto layout: its layers stay where they are, now placed freely.
      // (Into auto layout, the core takes their free places off.)
      if ("display" in changes && item.kind === "frame" && B.readStyle(item.classes).layout && !/flex/.test(String(changes.display ?? ""))) {
        ops.push(
          ...B.outOfFlow({
            frame: item,
            children: item.children.map((id) => ({ id, box: boxes[id] })),
            frameBox: boxes[item.id] ?? { x: 0, y: 0, w: 0, h: 0 },
          }),
        );
      }
      // A frame turning another way: its layers keep their Fixed, Hug and Fill.
      if ("flex-direction" in changes && item.kind === "frame") {
        const from = item.classes.includes("flex-col") ? "column" : "row";
        const to = String(changes["flex-direction"] ?? "row");
        const items = B.readStyle(item.classes).align ?? "stretch";
        for (const id of item.children) {
          const child = byId(id);
          if (!child || from === to) continue;
          const kept = B.syncSizeModes(child.classes, from, to, items);
          if (kept.add.length || kept.remove.length) ops.push({ type: "set_classes", node: id, ...kept });
        }
      }
    }
    unsupported = [...refused];
    drawActions();
    return write(ops);
  }

  /** A header's action: a full-width button in the panel's own look, with its icon (properties.css). */
  function headerAction(icon, label, keys = "") {
    const made = el("button", { type: "button", className: "header-action", title: keys ? `${label} (${keys})` : label });
    if (window.mergetrayLayerIcon) made.append(window.mergetrayLayerIcon(icon));
    made.append(label);
    return made;
  }

  /** The sketch's own part of the properties panel. */
  function drawActions() {
    if (!isOpen()) return;
    const parts = [];
    if (error) parts.push(el("p", { className: "error", role: "alert", textContent: error }));
    if (unsupported.length)
      parts.push(
        el("p", {
          role: "status",
          textContent: `Not written: ${unsupported.join(", ")}. A sketch's layers take only classes and text, not other attributes.`,
        }),
      );
    const chosen = selected.map(byId).filter(Boolean);
    const buttons = el("div", { className: "buttons" });
    // Something just drawn or pasted, not rendered yet: its own panel comes with it.
    if (!chosen.length && selected.length && selected.every((id) => pendingOf(id))) {
      actions.replaceChildren(...parts);
      return;
    }
    if (!chosen.length) {
      // Nothing selected: the board itself, with the inspector's own color control.
      canvasSection ??= window.mergetrayCanvas?.colorSection?.(
        "Canvas",
        "Background",
        () => (backgroundWaiting !== null ? backgroundWaiting || "transparent" : (board?.background ?? "transparent")),
        chooseBackground,
      );
      if (canvasSection) {
        canvasSection.show();
        parts.push(canvasSection.element);
      }
      parts.push(el("p", { textContent: "Select a layer to change it. Hold ⌥ while dragging to put a layer inside a frame." }));
    }
    if (chosen.length > 1) {
      const { chosen: framing, why } = framable();
      const button = headerAction("frame", "Frame selection", "⌥⌘G");
      button.disabled = !framing;
      button.addEventListener("click", frameSelected);
      buttons.append(button);
      if (why) parts.push(el("p", { textContent: why }));
    }
    // Convert is for a frame.
    if (chosen.length === 1 && chosen[0].kind === "frame") {
      const convert = headerAction("component", "Convert to component");
      convert.addEventListener("click", () => startConvert(chosen[0]));
      buttons.append(convert);
    }
    if (buttons.childElementCount) parts.push(buttons);
    actions.replaceChildren(...parts);
  }

  /* Copy, cut, paste and duplicate: a layer with everything in it. */
  const CLIPBOARD = "mergetray-sketch-clipboard";
  const CLIPBOARD_KIND = "mergetray-sketch-layers";
  /** The selected layers, without one that's inside another selected one. */
  const topSelected = () => {
    const chosen = selected.filter((id) => byId(id));
    return chosen.filter((id) => !chosen.some((other) => other !== id && B.within(items, [other]).has(id)));
  };
  /** What's copied: each layer's JSX from the core, and where it was. */
  async function copied(ids) {
    const jsx = await ask({ ask: "copy", sketchId: openId, nodes: ids });
    return {
      kind: CLIPBOARD_KIND,
      repository: sketch()?.repositoryId ?? null,
      layers: ids.map((id, index) => {
        const item = byId(id);
        const box = boxes[id] ?? null;
        const parentBox = item?.parent ? boxes[item.parent] : null;
        return {
          node: id,
          sketch: openId,
          jsx: jsx[index],
          // What it is, apart from ids and names: pasted onto the same thing (a copy of it, say), it goes beside it.
          shape: B.treeShape(items, id),
          box,
          offset: box && parentBox ? { x: Math.round(box.x - parentBox.x), y: Math.round(box.y - parentBox.y) } : null,
        };
      }),
    };
  }
  const readClipboard = (text) => {
    try {
      const record = JSON.parse(text ?? "null");
      return record?.kind === CLIPBOARD_KIND && Array.isArray(record.layers) ? record : null;
    } catch {
      return null;
    }
  };
  /** Copies to the app's own clipboard, which every sketch's board shares, and the Mac's. */
  async function copySelection() {
    const ids = topSelected();
    if (!ids.length) return null;
    const record = copied(ids);
    // The Mac's clipboard is written while the key is still being pressed, as it allows.
    try {
      const text = record.then((done) => new Blob([JSON.stringify(done)], { type: "text/plain" }));
      navigator.clipboard?.write?.([new ClipboardItem({ "text/plain": text })]).catch(() => {});
    } catch {
      // Not offered here: the app's own clipboard does.
    }
    try {
      const done = await record;
      localStorage.setItem(CLIPBOARD, JSON.stringify(done));
      return done;
    } catch (caught) {
      showError(caught);
      return null;
    }
  }
  async function cutSelection() {
    const done = await copySelection();
    if (!done) return;
    selected = [];
    toPage({ type: "board-preview", layers: done.layers.map((layer) => ({ id: layer.node, hidden: true })) });
    drawActions();
    await write(done.layers.map((layer) => ({ type: "delete", node: layer.node })));
  }
  const viewMiddle = () => B.toBoard(view, { x: boardEl.clientWidth / 2, y: boardEl.clientHeight / 2 });
  /** Pastes copied layers as one gesture, and selects them. */
  async function pasteLayers(record, { duplicate = false, into = false } = {}) {
    if (!record?.layers?.length) return;
    const ops = B.pastePlan({ layers: record.layers, selected, items, boxes, sketchId: openId, center: viewMiddle(), duplicate, into });
    // Each copy shows at once where it'll land: a clone of its original when it's on this board.
    const keys = ops.map((op, index) => {
      const key = `paste-${++standInCount}`;
      const layer = record.layers[index];
      const size = layer.box ?? { w: 40, h: 40 };
      let box = { x: op.x, y: op.y, w: size.w, h: size.h };
      if (op.parent && boxes[op.parent]) {
        const room = boxes[op.parent].inner ?? boxes[op.parent];
        const parent = byId(op.parent);
        const direction = parent ? directionOf(parent) : null;
        if (direction) {
          const made = B.gapShifts({ siblings: slotBoxes(parent, null), dragged: { id: key, box }, slot: op.index, direction, gap: boxes[op.parent]?.gap ?? 0, start: startOf(parent) });
          box = { ...box, ...made.dest };
          toPage({ type: "board-preview", layers: Object.entries(made.shifts).map(([id, translate]) => ({ id, translate, ease: calm.matches ? false : 200 })) });
        } else box = { ...box, x: room.x + op.x, y: room.y + op.y };
      }
      const here = layer.sketch === openId && boxes[layer.node];
      if (here) toPage({ type: "board-standin", key, box, cloneOf: layer.node });
      pending.push({ key, id: null, box, kind: byId(layer.node)?.kind ?? "frame", ghost: !here });
      return key;
    });
    selected = keys;
    drawActions();
    glideMarks();
    paintSoon();
    const created = await write(ops, { standIns: keys });
    if (created?.length) {
      toPage({ type: "board-select", node: selected[0], nodes: selected });
      drawActions();
      paintSoon();
    }
  }
  async function paste(text) {
    let record = readClipboard(text);
    if (!record) {
      try {
        record = readClipboard(localStorage.getItem(CLIPBOARD));
      } catch {
        record = null;
      }
    }
    await pasteLayers(record);
  }
  /** The app's own clipboard: what was last copied on any sketch's board. */
  const appClipboard = () => {
    try {
      return readClipboard(localStorage.getItem(CLIPBOARD));
    } catch {
      return null;
    }
  };
  /** The frame Paste into puts layers in: the one selected. */
  const pasteTarget = () => (selected.length === 1 && byId(selected[0])?.kind === "frame" ? byId(selected[0]) : null);
  /** Paste into (⇧⌘V): inside the selected frame, even when it's what was copied. */
  function pasteInto() {
    return pasteLayers(appClipboard(), { into: Boolean(pasteTarget()) });
  }
  async function duplicateSelection() {
    const ids = topSelected();
    if (!ids.length) return;
    try {
      await pasteLayers(await copied(ids), { duplicate: true });
    } catch (caught) {
      showError(caught);
    }
  }
  /** Whether the keys are someone else's: text being typed, or a field. */
  const typingElsewhere = () => {
    const at = document.activeElement;
    return Boolean(editing) || Boolean(at?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=false])")) || Boolean(document.getElementById("sketch-convert"));
  };
  // The Edit menu's Copy, Cut and Paste (and a browser's) come as these events.
  let clipboardKeyAt = -Infinity; // the keys did it already
  let pasteWaiting = 0; // ⌘V, until its paste event comes or doesn't
  for (const type of ["copy", "cut", "paste"]) {
    document.addEventListener(type, (event) => {
      if (!isOpen() || typingElsewhere()) return;
      if (type === "paste") clearTimeout(pasteWaiting);
      else if (performance.now() - clipboardKeyAt < 300 || !topSelected().length) return;
      pasteWaiting = 0;
      event.preventDefault();
      if (type === "copy") copySelection();
      else if (type === "cut") cutSelection();
      else paste(event.clipboardData?.getData("text/plain"));
    });
  }

  /* Nudging with the arrow keys */
  // A burst of presses is one step: shown at once, written once they stop.
  let nudging = null; // { from: boxes before, offsets, timer }
  let slotting = false; // a slot move on its way, until the page renders it
  function nudgeSelection(event) {
    const chosen = B.outermost(items, selected).map(byId).filter((item) => item && boxes[item.id]);
    if (!chosen.length) return;
    const one = chosen.length === 1 ? chosen[0] : null;
    const parent = one?.parent ? byId(one.parent) : null;
    const direction = parent ? directionOf(parent) : null;
    if (one && direction) return nudgeSlot(one, parent, direction, event.key);
    const step = B.nudge(event);
    if (!step) return;
    nudging ??= { from: Object.fromEntries(chosen.map((item) => [item.id, { ...boxes[item.id] }])), offsets: {}, timer: 0 };
    const layers = [];
    for (const item of chosen) {
      // In an auto layout frame a layer doesn't move freely.
      if (item.parent && directionOf(byId(item.parent))) continue;
      nudging.from[item.id] ??= { ...boxes[item.id] };
      const from = nudging.from[item.id];
      const [dx, dy] = nudging.offsets[item.id] ?? [0, 0];
      let box = { ...from, x: from.x + dx + step.dx, y: from.y + dy + step.dy };
      const parentBox = item.parent ? boxes[item.parent] : null;
      if (parentBox) {
        const kept = B.clampInto(box, parentBox);
        const room = parentBox.inner ?? parentBox;
        box = { ...box, x: room.x + kept.x, y: room.y + kept.y };
      }
      nudging.offsets[item.id] = [box.x - from.x, box.y - from.y];
      boxes[item.id] = box;
      layers.push({ id: item.id, translate: nudging.offsets[item.id], ease: calm.matches ? false : 90 });
    }
    if (!layers.length) return;
    toPage({ type: "board-preview", layers });
    glideMarks();
    paintSoon();
    clearTimeout(nudging.timer);
    nudging.timer = setTimeout(writeNudge, 300);
  }
  function writeNudge() {
    const done = nudging;
    nudging = null;
    if (!done) return null;
    clearTimeout(done.timer);
    const ops = [];
    for (const [id, [dx, dy]] of Object.entries(done.offsets)) {
      const item = byId(id);
      if (!item || (!dx && !dy)) continue;
      if (!item.parent) {
        const draft = placedDraft(id);
        ops.push({ type: "place", node: id, x: Math.round((draft?.x ?? 0) + dx), y: Math.round((draft?.y ?? 0) + dy) });
      } else if (boxes[item.parent]) {
        const at = B.clampInto(boxes[id], boxes[item.parent]);
        ops.push(...placeOps(item, at.x, at.y));
      }
    }
    if (ops.length) return write(ops);
    toPage({ type: "board-clear" });
    return null;
  }
  /** Along an auto layout frame, a slot earlier or later, as if dragged there: the others slide. */
  function nudgeSlot(item, parent, direction, key) {
    if (slotting) return;
    const index = B.nudgeSlot(parent.children, item.id, key, direction);
    if (index === null) return;
    const siblings = slotBoxes(parent, item.id);
    const from = boxes[item.id];
    const made = B.gapShifts({ siblings, dragged: { id: item.id, box: from }, slot: index, direction, gap: boxes[parent.id]?.gap ?? 0 });
    const ease = calm.matches ? false : 200;
    const layers = Object.entries(made.shifts).map(([id, translate]) => ({ id, translate, ease }));
    layers.push({ id: item.id, translate: [made.dest.x - from.x, made.dest.y - from.y], ease });
    toPage({ type: "board-preview", layers });
    boxes[item.id] = { ...from, x: made.dest.x, y: made.dest.y };
    glideMarks();
    paintSoon();
    slotting = true;
    write([{ type: "move", node: item.id, parent: parent.id, index, x: 0, y: 0 }]).finally(() => {
      // Until the page has it in its new place: its boxes are the old ones till then.
      const done = () => (slotting = false);
      setTimeout(done, 400);
    });
  }

  /* Frame selection */
  let framed = 0;
  /**
   * What Frame selection frames: the outermost selected layers, in paint order, when they're
   * all in one place (the board, or one frame). Null, with why, when they aren't.
   */
  function framable() {
    const chosen = B.outermost(items, selected).map(byId).filter((item) => item && boxes[item.id]);
    if (!chosen.length) return { chosen: null, why: "" };
    if (chosen.some((item) => item.parent !== chosen[0].parent)) return { chosen: null, why: "Frame selection frames layers that are in the same frame, or all on the board." };
    const order = items.map((item) => item.id);
    chosen.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
    return { chosen, why: "" };
  }
  /** ⌥⌘G, the Frame selection button and the board's menu: a new frame around the selection, where it is. */
  async function frameSelected() {
    const { chosen, why } = framable();
    if (!chosen) {
      if (why) showError(new Error(why));
      return null;
    }
    framed += 1;
    const name = `Frame ${items.filter((item) => item.kind === "frame").length + framed}`;
    const parentId = chosen[0].parent;
    // Framing never moves anything. In a Flex frame the new one is Flex, arranged as its parent
    // arranges (board.js frameInFlex), in the first one's slot; elsewhere, free, at their bounds.
    const flexParent = parentId && directionOf(byId(parentId)) ? byId(parentId) : null;
    let where = {};
    if (parentId && !flexParent) {
      // In the frame they're in, just in front of the front one of them, at their bounds.
      const parent = byId(parentId);
      const front = Math.max(...chosen.map((item) => parent.children.indexOf(item.id)));
      const bounds = B.selectionBounds(chosen.map((item) => boxes[item.id]));
      where = { parent: parentId, index: front + 1, at: boxes[parentId] ? B.clampInto(bounds, boxes[parentId]) : { x: 0, y: 0 } };
    }
    const ops = flexParent
      ? B.frameInFlex({ parent: flexParent, chosen, name, boxes })
      : B.frameSelection(chosen.map((item) => ({ id: item.id, box: boxes[item.id] })), name, where);
    const created = await write(ops);
    if (created?.[0]) {
      // The new frame, selected, with its Layout open: the inspector shows what it took on.
      select(created[0]);
      window.mergetrayCanvas?.openSection?.("Layout");
    }
    return created?.[0] ?? null;
  }

  /*
   * A shape's inspector asks the sketch where the selection is, and to move or line it up:
   * on a sketch a layer's place is its board place or its offset in a free frame, not CSS.
   */
  const placeable = () => B.outermost(items, selected).map(byId).filter((item) => item && boxes[item.id]);
  const roomOf = (item) => (item.parent ? (boxes[item.parent]?.inner ?? boxes[item.parent] ?? null) : null);
  /** The ops putting each layer's box at `to(item, box)`, in its free frame or on the board. */
  function placeAt(chosen, to) {
    const ops = [];
    for (const item of chosen) {
      const box = boxes[item.id];
      const at = to(item, box);
      if (!at || (at.x === box.x && at.y === box.y)) continue;
      if (!item.parent) {
        const draft = placedDraft(item.id);
        ops.push({ type: "place", node: item.id, x: Math.round((draft?.x ?? box.x) + at.x - box.x), y: Math.round((draft?.y ?? box.y) + at.y - box.y) });
        continue;
      }
      // In auto layout, its frame places it.
      if (directionOf(byId(item.parent))) continue;
      const room = roomOf(item);
      if (room) ops.push(...placeOps(item, at.x - room.x, at.y - room.y));
    }
    return ops.length ? write(ops) : null;
  }
  window.mergetraySketchShape = {
    /** Where the first selected layer is: in its frame, or on the board. */
    place() {
      const item = byId(selected[0]);
      const box = item ? boxes[item.id] : null;
      if (!box) return null;
      const room = roomOf(item);
      return room ? { x: box.x - room.x, y: box.y - room.y } : { x: box.x, y: box.y };
    },
    moveTo(where) {
      const chosen = placeable();
      return placeAt(chosen, (item, box) => {
        const room = roomOf(item) ?? { x: 0, y: 0 };
        return { x: where.x === undefined ? box.x : room.x + where.x, y: where.y === undefined ? box.y : room.y + where.y };
      });
    },
    /** Something to line up with: a free frame the layers are in, or the others selected. */
    canAlign() {
      const chosen = placeable();
      return chosen.length > 1 || chosen.some((item) => item.parent && !directionOf(byId(item.parent)));
    },
    align(side) {
      const chosen = placeable();
      const around = chosen.length > 1 ? B.selectionBounds(chosen.map((item) => boxes[item.id])) : null;
      return placeAt(chosen, (item, box) => {
        const room = item.parent ? roomOf(item) : around;
        if (!room) return null;
        const x = { left: room.x, center: room.x + (room.w - box.w) / 2, right: room.x + room.w - box.w }[side] ?? box.x;
        const y = { top: room.y, middle: room.y + (room.h - box.h) / 2, bottom: room.y + room.h - box.h }[side] ?? box.y;
        return { x: Math.round(x), y: Math.round(y) };
      });
    },
  };

  /** Remove frame (⇧⌘G): the selected frame's layers back in its slot, in order, and the frame gone. */
  const unframable = () => {
    const frame = selected.length === 1 ? byId(selected[0]) : null;
    return frame?.kind === "frame" && frame.children.length ? frame : null;
  };
  async function removeFrame() {
    const frame = unframable();
    if (!frame) return null;
    const flex = Boolean(frame.parent && directionOf(byId(frame.parent)));
    const layers = [...frame.children];
    const done = await write(B.unframeOps({ items, boxes, frame: frame.id, flex }));
    // Its layers, selected where they are now.
    if (done !== null) {
      selected = layers;
      toPage({ type: "board-select", node: layers[0], nodes: layers });
      drawActions();
      paintSoon();
    }
    return done;
  }

  /** Bring forward or send backward the selected layers, one place each. */
  function restackSelection(way) {
    const ops = B.restack(items, selected, way)
      .map(({ node, parent, index }) => {
        const item = byId(node);
        return item ? layerOp(item, { parent, index }) : null;
      })
      .filter(Boolean);
    return ops.length ? write(ops) : null;
  }
  /** Delete: what's selected goes at once, and comes back if the write fails. */
  function deleteSelection() {
    const gone = selected.filter((id) => byId(id));
    if (!gone.length) return null;
    // A layer inside another going too goes with it.
    const tops = gone.filter((id) => !gone.some((other) => other !== id && B.within(items, [other]).has(id)));
    selected = [];
    toPage({ type: "board-preview", layers: tops.map((id) => ({ id, hidden: true })) });
    drawActions();
    return write(tops.map((id) => ({ type: "delete", node: id })));
  }

  /* The board's own menu, in place of the web view's: right-click on the board. */
  const boardMenu = el("div", { className: "menu board-menu", hidden: true });
  boardMenu.setAttribute("role", "menu");
  boardMenu.setAttribute("aria-label", "Sketch");
  document.body.append(boardMenu);
  const menuOpen = () => !boardMenu.hidden;
  function closeBoardMenu() {
    boardMenu.hidden = true;
  }
  const hasClipboard = () => {
    try {
      return Boolean(readClipboard(localStorage.getItem(CLIPBOARD)));
    } catch {
      return false;
    }
  };
  function openBoardMenu(x, y) {
    const entry = (label, key, enabled, run) => {
      const item = el("button", { type: "button", disabled: !enabled }, el("span", { textContent: label }), el("kbd", { textContent: key }));
      item.setAttribute("role", "menuitem");
      item.addEventListener("click", () => {
        closeBoardMenu();
        run();
      });
      return item;
    };
    const line = () => el("hr");
    const some = selected.some((id) => byId(id));
    boardMenu.replaceChildren(
      ...(some
        ? [
            entry("Frame selection", "⌥⌘G", Boolean(framable().chosen), frameSelected),
            ...(unframable() ? [entry("Remove frame", "⇧⌘G", true, removeFrame)] : []),
            line(),
            entry("Bring forward", "⌘]", B.restack(items, selected, "forward").length > 0, () => restackSelection("forward")),
            entry("Send backward", "⌘[", B.restack(items, selected, "backward").length > 0, () => restackSelection("backward")),
            line(),
            entry("Duplicate", "⌘D", true, duplicateSelection),
            ...(pasteTarget() ? [entry("Paste into", "⇧⌘V", hasClipboard(), pasteInto)] : []),
            entry("Delete", "⌫", true, deleteSelection),
          ]
        : [entry("Paste", "⌘V", hasClipboard(), () => paste(null))]),
    );
    boardMenu.hidden = false;
    const wide = boardMenu.offsetWidth;
    const tall = boardMenu.offsetHeight;
    boardMenu.style.left = `${Math.max(8, Math.min(x, innerWidth - wide - 8))}px`;
    boardMenu.style.top = `${Math.max(8, Math.min(y, innerHeight - tall - 8))}px`;
    boardMenu.querySelector("button:not(:disabled)")?.focus();
  }
  boardEl.addEventListener("contextmenu", (event) => {
    // Typing in a text keeps the web view's own menu: spelling, copy and paste.
    if (editor && editor.contains(event.target)) return;
    event.preventDefault();
    if (!isOpen()) return;
    finishEditing();
    // A layer right-clicked that isn't selected is selected first, unless the click is inside
    // the selection's box on the selection itself: a gap between selected layers, a layer inside
    // one, or the frame they're all in. An unrelated layer in front of the box is selected.
    const label = event.target.closest?.(".label");
    const at = atBoard(event);
    const hit = B.hitTest(items, at);
    const id = label?.dataset.id ?? B.clickTarget(items, hit, selected);
    const held = selected.map((each) => boxes[each]).filter(Boolean);
    const bounds = held.length ? B.selectionBounds(held) : null;
    const inBox = Boolean(bounds) && !label && at.x >= bounds.x && at.x <= bounds.x + bounds.w && at.y >= bounds.y && at.y <= bounds.y + bounds.h;
    const inSelection = inBox && B.keepsSelection(items, hit, selected);
    if (id && !selected.includes(id) && !inSelection) select(id);
    openBoardMenu(event.clientX, event.clientY);
  });
  boardMenu.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closeBoardMenu();
      boardEl.focus();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const stops = [...boardMenu.querySelectorAll("button:not(:disabled)")];
    const next = stops.indexOf(document.activeElement) + (event.key === "ArrowDown" ? 1 : -1);
    stops.at(next % stops.length)?.focus();
  });
  addEventListener(
    "pointerdown",
    ({ target }) => {
      if (menuOpen() && !boardMenu.contains(target)) closeBoardMenu();
    },
    true,
  );
  boardEl.addEventListener("wheel", closeBoardMenu, { passive: true });

  /* Convert to component */
  async function libraryFolders() {
    const page = params().get("page");
    if (!page) return null;
    try {
      const answer = await fetch(`/library?page=${encodeURIComponent(page)}`, { headers: HEADERS });
      if (!answer.ok) return null;
      const library = await answer.json();
      const folders = [...new Set((library.components ?? []).map((one) => one.folder).filter(Boolean))];
      return folders.length ? folders : ["ui"];
    } catch {
      return null;
    }
  }
  const camel = (name) => {
    const words = name.split(/[^a-zA-Z0-9]+/).filter(Boolean);
    const joined = words.map((word, index) => (index ? word[0].toUpperCase() + word.slice(1) : word.toLowerCase())).join("");
    return /^[a-zA-Z_]/.test(joined) ? joined : `text${joined}`;
  };
  async function startConvert(item) {
    let target = item;
    if (item.kind !== "frame") {
      // A loose layer is framed first, then converted.
      if (item.parent) return showError("Only a frame can become a component. Select its frame.");
      const id = await frameSelected();
      target = id ? byId(id) : null;
      if (!target) return;
    }
    const folders = await libraryFolders();
    const texts = items.filter((one) => one.kind === "text" && B.within(items, [target.id]).has(one.id) && one.id !== target.id);
    const dialog = el("div", { className: "dialog", role: "dialog" });
    dialog.setAttribute("aria-modal", "true");
    dialog.setAttribute("aria-label", "Convert to component");
    const nameInput = el("input", { value: target.name.replace(/^Frame \d+$/, "") || "", placeholder: "Pricing card" });
    const folder = el("select", {});
    for (const each of folders ?? ["ui"]) folder.append(el("option", { value: each, textContent: each }));
    const props = texts.map((text) => {
      const check = el("input", { type: "checkbox", checked: true });
      const propName = el("input", { value: camel(text.name), "aria-label": `Prop name for ${text.name}` });
      return { node: text.id, check, propName, row: el("label", { className: "prop" }, check, propName, el("span", { className: "value", textContent: text.text ?? "" })) };
    });
    const preview = el("iframe", { title: "Preview" });
    const draftId = target.draft;
    if (pageUrl) preview.src = `${pageUrl.replace(/\/$/, "")}/${draftId}`;
    const failure = el("p", { className: "error", role: "alert", hidden: true });
    const primary = el("button", { type: "submit", className: "button button-primary", textContent: "Convert", disabled: !folders });
    const cancel = el("button", { type: "button", className: "button", textContent: "Cancel" });
    const form = el(
      "form",
      { className: "dialog-body", style: "display: grid; gap: 12px" },
      field("Name", nameInput),
      field("Folder", folder),
      props.length ? el("div", { style: "display: grid; gap: 6px" }, el("span", { textContent: "Text props", style: "font-size: 12px; color: var(--quiet)" }), ...props.map((prop) => prop.row)) : null,
      preview,
      folders ? null : el("p", { className: "error", textContent: "Create your design system first: Convert adds the component to it. Use Design system in the left panel." }),
      failure,
      el("footer", {}, cancel, primary),
    );
    dialog.append(el("h2", { textContent: "Convert to component" }), form);
    const layer = el("div", { id: "sketch-convert" }, dialog);
    const close = () => {
      layer.remove();
      boardEl.focus();
    };
    cancel.addEventListener("click", close);
    layer.addEventListener("keydown", (event) => {
      event.stopPropagation();
      if (event.key === "Escape") close();
    });
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (!nameInput.value.trim()) {
        failure.hidden = false;
        failure.textContent = "Give the component a name.";
        return;
      }
      primary.disabled = true;
      try {
        await ask({
          ask: "convert",
          sketchId: openId,
          node: target.id,
          name: nameInput.value,
          folder: folder.value,
          props: props.filter((prop) => prop.check.checked).map((prop) => ({ node: prop.node, name: prop.propName.value.trim() })),
        });
        close();
        const at = opening;
        const next = await ask({ ask: "board", sketchId: openId });
        if (at === opening) setBoard(next);
        toPage({ type: "board-settle" });
        // The Design system section follows the agent writing its design file.
        window.mergetrayFollowDesign?.();
      } catch (caught) {
        failure.hidden = false;
        failure.textContent = caught instanceof Error ? caught.message : String(caught);
        primary.disabled = false;
      }
    });
    document.body.append(layer);
    nameInput.focus();
  }

  /* Text */
  let editor = null;
  function placeEditor() {
    if (!editor || !editing) return;
    const box = boxes[editing.id] ?? editing.box;
    if (!box) return;
    const at = B.toScreen(view, box);
    editor.style.transform = `translate(${Math.round(at.x)}px, ${Math.round(at.y)}px) scale(${view.zoom})`;
  }
  function startEditing(id, selectAll, fresh = false) {
    const item = byId(id);
    const box = boxes[id];
    if (!box) {
      // Drawn just now: the page shows it in a moment.
      editing = { id, waiting: true, selectAll, fresh };
      return;
    }
    editing = { id, before: item?.text ?? "", fresh };
    selected = [id];
    editor?.remove();
    editor = el("div", { className: "editor", contentEditable: "plaintext-only", spellcheck: false, textContent: item?.text ?? "" });
    styleEditor(fonts[id] ?? {}, box);
    marks.append(editor);
    // The page's own text stays hidden under the editor through every render
    // (an inspector change renders the layer again) until typing ends.
    toPage({ type: "board-preview", layers: [{ id, hidden: true }] });
    toPage({ type: "board-hold", node: id });
    placeEditor();
    editor.focus();
    const range = document.createRange();
    range.selectNodeContents(editor);
    if (!selectAll) range.collapse(false);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    paintSoon();
  }
  /*
   * The page's fonts, for the editor: the helper sends the files its texts use (this document
   * doesn't have the app's fonts). Each is added under a name of the canvas's own, so a page's
   * font can never restyle the canvas; the editor asks for that name first, then the page's.
   */
  const PAGE_FONT = "mt-page ";
  const GENERIC_FONTS = new Set([
    "serif", "sans-serif", "monospace", "cursive", "fantasy", "system-ui", "emoji", "math", "fangsong",
    "ui-serif", "ui-sans-serif", "ui-monospace", "ui-rounded", "-apple-system", "blinkmacsystemfont", "inherit", "initial", "unset",
  ]);
  const quoted = (name) => `"${name.replace(/["\\]/g, "")}"`;
  /** A page's font-family list, with the canvas's copy of each named font first. */
  function editorFamily(list) {
    return String(list)
      .split(",")
      .map((name) => name.trim().replace(/^["']|["']$/g, ""))
      .filter(Boolean)
      .flatMap((name) => (GENERIC_FONTS.has(name.toLowerCase()) || name.startsWith("var(") ? [name] : [quoted(PAGE_FONT + name), quoted(name)]))
      .join(", ");
  }
  // Faces already added, by family, descriptors and source size: a reloaded page sends the same
  // files again, and each copy would otherwise stay in document.fonts while the canvas is open.
  const pageFontsAdded = new Set();
  function addPageFonts(faces) {
    if (!Array.isArray(faces) || typeof FontFace !== "function") return;
    for (const face of faces.slice(0, 200)) {
      const source = face?.data instanceof ArrayBuffer ? face.data : typeof face?.source === "string" ? face.source : null;
      if (typeof face?.family !== "string" || !source) continue;
      try {
        const descriptors = Object.fromEntries(
          ["weight", "style", "stretch", "unicodeRange"].filter((key) => typeof face.descriptors?.[key] === "string").map((key) => [key, face.descriptors[key]]),
        );
        const size = typeof source === "string" ? `s${source.length}:${source.slice(0, 256)}` : `b${source.byteLength}`;
        const key = JSON.stringify([face.family, descriptors.weight, descriptors.style, descriptors.stretch, descriptors.unicodeRange, size]);
        if (pageFontsAdded.has(key)) continue;
        const made = new FontFace(PAGE_FONT + face.family, source, descriptors);
        pageFontsAdded.add(key);
        document.fonts.add(made);
        made.load().catch(() => {
          document.fonts.delete(made);
          pageFontsAdded.delete(key);
        });
      } catch {
        // A face this web view can't read: the editor falls back to the page's name.
      }
    }
  }
  /** The editor looks like the text it's over: its font, as the page last rendered it. */
  function styleEditor(font, box) {
    Object.assign(editor.style, {
      font: `${font.style ?? "normal"} ${font.weight ?? 400} ${font.size ?? "16px"} / ${font.lineHeight ?? "normal"} ${editorFamily(font.family ?? "system-ui")}`,
      textTransform: font.transform ?? "none",
      textDecorationLine: font.decoration ?? "none",
      letterSpacing: font.letterSpacing ?? "normal",
      color: font.color ?? "#111",
      textAlign: font.align ?? "left",
      whiteSpace: font.whiteSpace ?? "pre",
      minWidth: `${box.w}px`,
      width: font.whiteSpace === "pre-wrap" ? `${box.w}px` : "auto",
      minHeight: `${box.h}px`,
    });
  }
  // What the inspector changes that the editor shows at once, before the render.
  const EDITOR_STYLE = new Set(["font-family", "font-size", "font-weight", "font-style", "line-height", "letter-spacing", "color", "text-align", "text-transform", "text-decoration-line"]);
  function finishEditing() {
    if (!editing) return;
    const done = editing;
    editing = null;
    if (!done.waiting) toPage({ type: "board-hold", node: null });
    if (!editor) return paintSoon();
    const text = editor.innerText.replace(/\n$/, "");
    editor.remove();
    editor = null;
    getSelection()?.removeAllRanges();
    let written = null;
    if (!text.trim()) written = write([{ type: "delete", node: done.id }]);
    else if (text !== done.before) written = write([{ type: "set_text", node: done.id, text }]);
    else toPage({ type: "board-clear" });
    paintSoon();
    return written;
  }

  /* The mouse */
  // Where the board is, read once a gesture rather than on every move.
  let boardRect = null;
  addEventListener("resize", () => (boardRect = null));
  const pointer = (event) => {
    boardRect ??= boardEl.getBoundingClientRect();
    return { x: event.clientX - boardRect.left, y: event.clientY - boardRect.top };
  };
  const atBoard = (event) => B.toBoard(view, pointer(event));
  function follow(event, { move, end }) {
    boardEl.setPointerCapture?.(event.pointerId);
    let frameAsked = 0;
    let last = event;
    const onMove = (next) => {
      last = next;
      // One update a frame, however fast the pointer moves.
      if (frameAsked) return;
      frameAsked = requestAnimationFrame(() => {
        frameAsked = 0;
        move(last);
      });
    };
    const onEnd = (final) => {
      cancelAnimationFrame(frameAsked);
      boardEl.removeEventListener("pointermove", onMove);
      boardEl.removeEventListener("pointerup", onEnd);
      boardEl.removeEventListener("pointercancel", onEnd);
      move(final);
      end(final);
    };
    boardEl.addEventListener("pointermove", onMove);
    boardEl.addEventListener("pointerup", onEnd);
    boardEl.addEventListener("pointercancel", onEnd);
  }

  boardEl.addEventListener("pointerdown", (event) => {
    if (editor && event.target === editor) return; // placing the caret
    finishEditing();
    boardEl.focus();
    if (event.button === 1 || tool === "hand" || spacing) return panFrom(event);
    if (event.button !== 0 || pageState !== "ready") return;
    // A Control-click is the Mac's right-click: the menu (contextmenu) handles it, not a click.
    if (event.ctrlKey && !event.metaKey) return;
    const at = atBoard(event);
    const handle = event.target.closest?.(".handle");
    if (handle && selected.length === 1) return resizeFrom(event, byId(selected[0]), handle.dataset.side);
    if (handle && selected.length > 1) return resizeMany(event, handle.dataset.side);
    if (tool === "move") {
      const label = event.target.closest?.(".label");
      const hit = B.hitTest(items, at);
      // A click goes one level deeper each time (⌘: straight to the deepest); a label is its layer.
      const id = label?.dataset.id ?? B.clickTarget(items, hit, selected, event.metaKey);
      // On the empty board: a marquee selects what it touches.
      if (!id) return marqueeFrom(event, at);
      // Pressed inside what's selected: a drag moves the selection, and a click, let go
      // where it was pressed, selects the next level down.
      if (!label && !event.shiftKey && !event.metaKey && B.within(items, selected).has(hit)) {
        return moveFrom(event, at, {
          clicked: () => {
            if (selected.length !== 1 || selected[0] !== id) select(id);
          },
        });
      }
      if (!selected.includes(id) || event.shiftKey) select(id, event.shiftKey);
      if (!event.shiftKey) moveFrom(event, at);
      return;
    }
    drawFrom(event, at);
  });
  boardEl.addEventListener("dblclick", (event) => {
    if (tool !== "move") return;
    const id = B.hitTest(items, atBoard(event));
    if (byId(id)?.kind === "text") startEditing(id, false);
  });
  boardEl.addEventListener("pointermove", (event) => {
    if (event.buttons || gesture) return;
    // What a click here would select.
    const next = tool === "move" && pageState === "ready" ? B.clickTarget(items, B.hitTest(items, atBoard(event)), selected, event.metaKey) : null;
    // A layer under the pointer can be picked up.
    boardEl.classList.toggle("over-layer", Boolean(next) && !spacing);
    if (next !== hovered) {
      hovered = next;
      paintSoon();
    }
  });
  boardEl.addEventListener("pointerleave", () => {
    hovered = null;
    paintSoon();
  });

  function panFrom(event) {
    const from = { x: event.clientX - view.x, y: event.clientY - view.y };
    boardEl.classList.add("panning");
    follow(event, {
      move: (next) => {
        view.x = next.clientX - from.x;
        view.y = next.clientY - from.y;
        paint();
      },
      end: () => boardEl.classList.remove("panning"),
    });
  }

  /** Draws a new layer: inside the frame it's drawn in, or on the board. */
  let standInCount = 0;
  /**
   * Draws a new layer, inside the frame it's drawn in or on the board. It's
   * real from the first move: a stand-in with its fill tracks the pointer,
   * and it's selected the moment the pointer comes up, while the write and
   * the page's render catch up behind it.
   */
  function drawFrom(event, start) {
    const kind = tool;
    const parentId = B.nestTarget(items, start, []);
    const parent = parentId ? byId(parentId) : null;
    const direction = parent ? directionOf(parent) : null;
    const key = `draw-${++standInCount}`;
    const tag = kind === "text" ? "p" : "div";
    const text = kind === "text" ? "Text" : null;
    // Shift draws a square, a circle or a 45° line; a text's height follows its lines, so not a text.
    const boxFor = (now, square = false) => {
      let box = B.drawnBox(start, now, kind === "text" ? "rect" : kind, square && kind !== "text");
      if (kind === "text") box = box.w >= 24 && Math.abs(now.x - start.x) >= 8 ? { ...box, h: 22 } : { x: Math.round(start.x), y: Math.round(start.y), w: 0, h: 22 };
      return box;
    };
    const show = (box, extra = {}) => {
      const classes = B.newClasses(kind, box);
      toPage({ type: "board-standin", key, box, tag, classes, text, style: { ...B.standInStyle(classes, kind), ...extra } });
    };
    let drawn = false;
    let latest = null;
    let square = event.shiftKey;
    gesture = { drawing: true, pointer: pointer(event) };
    const redraw = () => {
      const box = boxFor(latest, square);
      gesture.boxes = { [key]: box };
      // Outlined as it's drawn: it's the selection already.
      selected = [key];
      show(box);
      paint();
    };
    // Shift pressed or let go mid-drag changes the shape there and then, without a move.
    const onShift = (next) => {
      if (next.key !== "Shift" || square === next.shiftKey) return;
      square = next.shiftKey;
      if (drawn) redraw();
    };
    drawShift = onShift;
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        if (!drawn && Math.hypot(now.x - start.x, now.y - start.y) * view.zoom < 4) return;
        drawn = true;
        latest = now;
        square = next.shiftKey;
        gesture.pointer = pointer(next);
        redraw();
      },
      end: (last) => {
        drawShift = null;
        gesture = null;
        let box = boxFor(atBoard(last), Boolean(last.shiftKey));
        const classes = B.newClasses(kind, box);
        const count = items.filter((item) => item.kind === kind).length + pending.filter((one) => one.kind === kind).length + 1;
        const name = `${KINDS[kind]} ${count}`;
        let op;
        if (parent) {
          const at = B.clampInto(box, boxes[parentId]);
          if (direction) {
            // Into the flow: the others make room, and it shows in its slot.
            const siblings = slotBoxes(parent, null);
            const index = B.insertionIndex(siblings.map((each) => each.box), start, direction);
            const made = B.gapShifts({ siblings, dragged: { id: key, box: { ...box, w: box.w || 40 } }, slot: index, direction, gap: boxes[parentId]?.gap ?? 0, start: startOf(parent) });
            box = { ...box, x: made.dest.x, y: made.dest.y };
            const ease = calm.matches ? false : 200;
            toPage({ type: "board-preview", layers: Object.entries(made.shifts).map(([id, translate]) => ({ id, translate, ease })) });
            op = { type: "insert", parent: parentId, index, kind, name, classes, text, x: at.x, y: at.y };
          } else {
            const room = boxes[parentId].inner ?? boxes[parentId];
            box = { ...box, x: room.x + at.x, y: room.y + at.y };
            op = { type: "insert", parent: parentId, index: null, kind, name, classes, text, x: at.x, y: at.y };
          }
        } else op = { type: "create_draft", kind, name, x: box.x, y: box.y, classes, text };
        show(box);
        pending.push({ key, id: null, box: { ...box, w: box.w || 40 }, kind });
        tool = "move";
        drawTools();
        // Selected now, with its box and handles; the inspector follows once it renders.
        select(key);
        write([op], { standIns: [key] }).then((created) => {
          if (!created?.[0]) return paintSoon();
          if (selected.includes(created[0])) toPage({ type: "board-select", node: created[0], nodes: selected });
          if (kind === "text") startEditing(created[0], true, true);
          drawActions();
          paintSoon();
        });
        paintSoon();
      },
    });
  }

  /**
   * Moves the selection. A layer stays where it is (on the board, or in its
   * frame, kept inside it) unless ⌥ is held: then it goes into the frame
   * under the pointer, or onto the board when there's none.
   */
  /** The layers of a frame that slide while one is dragged through it, by id, with their boxes. */
  const slotBoxes = (frameItem, without) =>
    frameItem.children.filter((id) => id !== without && boxes[id]).map((id) => ({ id, box: boxes[id] }));
  const directionOf = (frameItem) => boxes[frameItem.id]?.layout ?? B.readStyle(frameItem.classes).layout;
  /** Where an auto layout frame's layers start along it: its first layer, or its inside. */
  const startOf = (frameItem) => {
    const kids = frameItem.children.map((id) => boxes[id]).filter(Boolean);
    const inner = boxes[frameItem.id]?.inner ?? boxes[frameItem.id];
    if (!kids.length) return inner ? { x: inner.x, y: inner.y } : { x: 0, y: 0 };
    return { x: Math.min(...kids.map((each) => each.x)), y: Math.min(...kids.map((each) => each.y)) };
  };

  /**
   * Moves the selection. A layer stays where it is (on the board, or in its
   * frame, kept inside it) unless ⌥ is held: then it goes into the frame
   * under the pointer, or onto the board when there's none. While held it
   * lifts; in an auto layout frame the others slide aside to open its slot;
   * in a free frame or on the board it snaps to its neighbours (not with ⌘).
   */
  function moveFrom(event, start, { clicked = null } = {}) {
    // A frame moving takes what's in it along: only the outermost of the selection move.
    const moving = B.outermost(items, selected).map(byId).filter((item) => item && boxes[item.id]);
    if (!moving.length) return;
    const one = moving.length === 1 ? moving[0] : null;
    const startBoxes = Object.fromEntries(moving.map((item) => [item.id, { ...boxes[item.id] }]));
    const motion = !calm.matches;
    let moved = false;
    let plan = null; // what letting go does
    // The slot in an auto layout frame, kept until the pointer is well past a
    // layer's middle, so it doesn't flick between two slots.
    let slot = { frame: null, index: null };
    const slotIn = (frameId, siblings, now, direction) => {
      const previous = slot.frame === frameId ? slot.index : null;
      const index = B.stableIndex(siblings.map((each) => each.box), now, direction, previous, 6 / view.zoom);
      slot = { frame: frameId, index };
      return index;
    };
    // The others sliding: what was sent last, so each change goes once, eased.
    let slid = {};
    let slidKey = "";
    let dest = null; // where the dragged layer lands in an auto layout frame
    let raised = false; // whether the page has it over every other layer
    gesture = { boxes: {}, pointer: pointer(event) };
    boardEl.classList.add("dragging");
    const slide = (key, shifts) => {
      if (key === slidKey) return [];
      slidKey = key;
      const layers = [];
      for (const id of new Set([...Object.keys(slid), ...Object.keys(shifts)])) {
        const [dx, dy] = shifts[id] ?? [0, 0];
        layers.push({ id, translate: [dx, dy], ease: motion ? 200 : false });
      }
      slid = shifts;
      return layers;
    };
    const update = (next) => {
      const now = atBoard(next);
      const dx = now.x - start.x;
      const dy = now.y - start.y;
      if (!moved && Math.hypot(dx, dy) * view.zoom < 4) return false;
      const first = !moved;
      moved = true;
      gesture.moving = true;
      gesture.pointer = pointer(next);
      gesture.into = null;
      gesture.bar = null;
      gesture.tip = null;
      gesture.guides = null;
      gesture.gaps = null;
      plan = { kind: "stay" };
      dest = null;
      const layers = [];
      let shifts = {};
      let shiftKey = "";
      // Several in one free frame or on the board: the box around them snaps, and they move with it.
      let together = [dx, dy];
      const home = moving[0].parent;
      if (!one && !next.metaKey && moving.every((item) => item.parent === home) && (!home || !directionOf(byId(home)))) {
        const union = B.selectionBounds(moving.map((item) => startBoxes[item.id]));
        const shiftedBox = { ...union, x: union.x + dx, y: union.y + dy };
        const others = (home ? byId(home).children : items.filter((each) => !each.parent).map((each) => each.id))
          .filter((id) => !moving.some((item) => item.id === id) && boxes[id])
          .map((id) => boxes[id]);
        const parentBox = home ? boxes[home] : null;
        const snapped = B.snap({ box: shiftedBox, others, parent: parentBox ? (parentBox.inner ?? parentBox) : null, threshold: 6 / view.zoom });
        together = [snapped.x - union.x, snapped.y - union.y];
        gesture.guides = snapped.guides;
        gesture.gaps = snapped.gaps;
      }
      // Raised over the board only while it has to pass over other layers: going into a
      // frame (⌥), or sliding through an auto layout one. Otherwise it keeps its place in
      // the stack, behind the layers in front of it.
      const raise = Boolean(one && ((next.altKey && B.nestTarget(items, now, [one.id])) || (one.parent && directionOf(byId(one.parent)))));
      for (const item of moving) {
        const from = startBoxes[item.id];
        let box = { ...from, x: from.x + together[0], y: from.y + together[1] };
        const parent = item.parent ? byId(item.parent) : null;
        const parentBox = parent ? boxes[parent.id] : null;
        const nesting = one && next.altKey;
        const free = !parent || !directionOf(parent);
        if (one && free && !nesting && !next.metaKey) {
          // Smart guides: edges and middles line up with the neighbours and the frame.
          const others = (parent ? parent.children : items.filter((each) => !each.parent).map((each) => each.id))
            .filter((id) => id !== item.id && boxes[id])
            .map((id) => boxes[id]);
          const snapped = B.snap({ box, others, parent: parentBox ? (parentBox.inner ?? parentBox) : null, threshold: 6 / view.zoom });
          box = { ...box, x: snapped.x, y: snapped.y };
          gesture.guides = snapped.guides;
          gesture.gaps = snapped.gaps;
        }
        if (parent && parentBox && !nesting && free) {
          // In a free frame, a plain drag keeps it inside.
          const kept = B.clampInto(box, parentBox);
          const room = parentBox.inner ?? parentBox;
          box = { ...box, x: room.x + kept.x, y: room.y + kept.y };
          if (one && B.isOutside(now, parentBox)) gesture.tip = `Hold ⌥ to take it out of ${parent.name}`;
        }
        gesture.boxes[item.id] = box;
        layers.push({ id: item.id, translate: [box.x - from.x, box.y - from.y], ...(first ? { lift: true } : {}), ...(first || raise !== raised ? { raise } : {}) });
      }
      if (one) {
        const target = B.nestTarget(items, now, [one.id]);
        const parent = one.parent ? byId(one.parent) : null;
        const parentAuto = parent && directionOf(parent);
        /** The dragged layer going into `frameItem` at its slot, the others making room. */
        const intoAuto = (frameItem, direction) => {
          const siblings = slotBoxes(frameItem, one.id);
          const index = slotIn(frameItem.id, siblings, now, direction);
          const same = frameItem.id === one.parent;
          const made = B.gapShifts({
            siblings,
            dragged: { id: one.id, box: startBoxes[one.id] },
            slot: index,
            direction,
            gap: boxes[frameItem.id]?.gap ?? 0,
            start: same ? null : startOf(frameItem),
          });
          Object.assign(shifts, made.shifts);
          dest = made.dest;
          shiftKey += `${frameItem.id}:${index};`;
          gesture.bar = insertionBar(frameItem, made.dest, startBoxes[one.id], direction);
          plan = { kind: "into", parent: frameItem.id, index };
        };
        /** The frame it's leaving closes up behind it. */
        const leaving = () => {
          if (!parentAuto) return;
          const made = B.gapShifts({ siblings: slotBoxes(parent, one.id), dragged: null, slot: null, direction: parentAuto, gap: boxes[parent.id]?.gap ?? 0, start: startOf(parent) });
          Object.assign(shifts, made.shifts);
          shiftKey += `left:${parent.id};`;
        };
        if (next.altKey) {
          if (target) {
            const frameItem = byId(target);
            const direction = directionOf(frameItem);
            gesture.into = target;
            if (target !== one.parent) leaving();
            if (direction) intoAuto(frameItem, direction);
            else {
              const at = B.clampInto(gesture.boxes[one.id], boxes[target]);
              // Out of its frame into one it's in: just in front of the frame it came out of.
              plan = { kind: "into", parent: target, index: B.aboveFrame(items, one.id, target), x: at.x, y: at.y };
            }
          } else if (one.parent) {
            leaving();
            gesture.tip = "Let go to put it on the board";
            // On the board, just in front of the frame it came out of there.
            plan = { kind: "board", index: B.aboveFrame(items, one.id, null) };
          }
        } else {
          if (target && target !== one.parent && !gesture.tip) gesture.tip = "Hold ⌥ to put inside";
          // In an auto layout frame, a plain drag reorders.
          if (parentAuto && boxes[parent.id]) intoAuto(parent, parentAuto);
        }
      }
      raised = raise;
      layers.push(...slide(shiftKey, shifts));
      toPage({ type: "board-preview", layers });
      paint();
      return true;
    };
    follow(event, {
      move: update,
      end: () => {
        boardEl.classList.remove("dragging");
        const final = gesture;
        gesture = null;
        if (!moved) {
          clicked?.();
          return paintSoon();
        }
        // The box comes back once the layer has settled where it's going.
        boxBackAt = performance.now() + (motion ? 240 : 0);
        setTimeout(paintSoon, motion ? 250 : 0);
        const ops = [];
        // The held layer settles: down from its lift, and into its slot.
        const settle = (id, box) =>
          toPage({ type: "board-preview", layers: [{ id, translate: [box.x - startBoxes[id].x, box.y - startBoxes[id].y], ease: motion ? 220 : false, lift: false }] });
        if (plan?.kind === "into") {
          const item = one;
          const parent = byId(plan.parent);
          const landed = dest ? { ...startBoxes[item.id], x: dest.x, y: dest.y } : final.boxes[item.id];
          if (!dest && plan.x !== undefined && boxes[plan.parent]) {
            const room = boxes[plan.parent].inner ?? boxes[plan.parent];
            Object.assign(landed, { x: room.x + plan.x, y: room.y + plan.y });
          }
          settle(item.id, landed);
          final.boxes[item.id] = landed;
          // The same slot (counted without it) as it had: nothing to write.
          const unmoved = plan.parent === item.parent && plan.index !== null && plan.index === parent.children.indexOf(item.id);
          if (!unmoved) ops.push({ type: "move", node: item.id, parent: plan.parent, index: plan.index, x: plan.x ?? 0, y: plan.y ?? 0 });
        } else if (plan?.kind === "board") {
          const box = final.boxes[one.id];
          settle(one.id, box);
          ops.push({ type: "move", node: one.id, parent: null, index: plan.index ?? null, x: Math.round(box.x), y: Math.round(box.y) });
        } else {
          for (const item of moving) {
            const box = final.boxes[item.id];
            settle(item.id, box);
            if (!item.parent) {
              const draft = placedDraft(item.id);
              const dx = box.x - startBoxes[item.id].x;
              const dy = box.y - startBoxes[item.id].y;
              if (dx || dy) ops.push({ type: "place", node: item.id, x: Math.round((draft?.x ?? 0) + dx), y: Math.round((draft?.y ?? 0) + dy) });
            } else {
              const parentBox = boxes[item.parent];
              if (!parentBox || directionOf(byId(item.parent))) continue;
              const at = B.clampInto(box, parentBox);
              ops.push(...placeOps(item, at.x, at.y));
            }
          }
        }
        // Until the render lands, the preview holds the layers where they settle.
        boxes = { ...boxes, ...final.boxes };
        glideMarks();
        if (ops.length) write(ops);
        else {
          // Back where it was: let it glide home, then let go of the preview.
          for (const item of moving) settle(item.id, startBoxes[item.id]);
          for (const item of moving) boxes[item.id] = startBoxes[item.id];
          toPage({ type: "board-preview", layers: slide("home", {}) });
          setTimeout(() => toPage({ type: "board-clear" }), motion ? 260 : 0);
        }
        paintSoon();
      },
    });
  }
  /** The bar where the dragged layer goes: down the middle of the room opened for it, capped at both ends. */
  function insertionBar(frameItem, landing, dragged, direction) {
    const frameBox = boxes[frameItem.id];
    if (!frameBox || !landing) return null;
    const inner = frameBox.inner ?? frameBox;
    const thick = 2 / view.zoom;
    if (direction === "column") {
      return { x: inner.x + 4, y: landing.y + dragged.h / 2 - thick / 2, w: Math.max(thick, inner.w - 8), h: thick, across: true };
    }
    return { x: landing.x + dragged.w / 2 - thick / 2, y: inner.y + 4, w: thick, h: Math.max(thick, inner.h - 8), across: false };
  }

  /** A marquee from the empty board: every layer on the board it touches, added to the selection with Shift. */
  function marqueeFrom(event, start) {
    const before = event.shiftKey ? [...selected] : [];
    let moved = false;
    gesture = { boxes: {}, pointer: pointer(event), marquee: null };
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        if (!moved && Math.hypot(now.x - start.x, now.y - start.y) * view.zoom < 3) return;
        moved = true;
        const rect = { x: Math.min(start.x, now.x), y: Math.min(start.y, now.y), w: Math.abs(now.x - start.x), h: Math.abs(now.y - start.y) };
        gesture.marquee = rect;
        const hits = B.marqueeHits(items, rect);
        selected = [...before, ...hits.filter((id) => !before.includes(id))].slice(0, MOST_SELECTED);
        paint();
      },
      end: () => {
        gesture = null;
        if (!moved) {
          if (!event.shiftKey) select(null);
          return paintSoon();
        }
        // The inspector and Layers follow, once.
        const chosen = selected;
        selected = [];
        if (chosen.length) {
          selected = chosen;
          toPage({ type: "board-select", node: chosen[0], nodes: chosen });
          drawActions();
        } else select(null);
        paintSoon();
      },
    });
  }

  /** The box around several layers, resized: each scales with it, as one gesture. */
  function resizeMany(event, side) {
    const chosen = B.outermost(items, selected).map(byId).filter((item) => item && boxes[item.id]);
    if (!chosen.length) return;
    const start = atBoard(event);
    const from = B.selectionBounds(chosen.map((item) => boxes[item.id]));
    const starts = chosen.map((item) => ({ ...boxes[item.id] }));
    gesture = { boxes: {}, pointer: pointer(event) };
    let moved = false;
    let keep = false;
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        const dx = now.x - start.x;
        const dy = now.y - start.y;
        if (!moved && Math.hypot(dx, dy) * view.zoom < 2) return;
        moved = true;
        // Shift keeps the shape, and so changes both sizes from any handle.
        keep = next.shiftKey;
        const to = B.resizedBox(from, side, dx, dy, keep);
        const scaled = B.scaleBoxes(starts, from, to);
        const across = keep || side.includes("e") || side.includes("w");
        const down = keep || side.includes("n") || side.includes("s");
        const layers = chosen.map((item, index) => {
          gesture.boxes[item.id] = scaled[index];
          const was = starts[index];
          return {
            id: item.id,
            translate: [scaled[index].x - was.x, scaled[index].y - was.y],
            width: across ? scaled[index].w : null,
            height: down && item.kind !== "text" ? scaled[index].h : null,
          };
        });
        toPage({ type: "board-preview", layers });
        paint();
      },
      end: () => {
        const final = gesture.boxes;
        gesture = null;
        if (!moved) return paintSoon();
        const across = keep || side.includes("e") || side.includes("w");
        const down = keep || side.includes("n") || side.includes("s");
        const ops = [];
        chosen.forEach((item, index) => {
          const box = final[item.id];
          const was = starts[index];
          const add = [];
          const remove = [];
          const parent = item.parent ? byId(item.parent) : null;
          const direction = parent ? directionOf(parent) : null;
          // As for one layer: in an auto layout frame, a dragged size is Fixed.
          const fixed = (axis) => direction && remove.push(...B.sizeModeClasses(item.classes, axis, "fixed", direction).remove);
          if (across) {
            add.push(`w-[${Math.round(box.w)}px]`);
            fixed("width");
          }
          if (down && item.kind !== "text") {
            add.push(`h-[${Math.round(box.h)}px]`);
            fixed("height");
          }
          if (add.length) ops.push({ type: "set_classes", node: item.id, add, remove });
          if (box.x === was.x && box.y === was.y) return;
          if (!item.parent) {
            const draft = placedDraft(item.id);
            ops.push({ type: "place", node: item.id, x: Math.round((draft?.x ?? 0) + box.x - was.x), y: Math.round((draft?.y ?? 0) + box.y - was.y) });
          } else if (boxes[item.parent] && !directionOf(byId(item.parent))) {
            const at = B.clampInto(box, boxes[item.parent]);
            ops.push(...placeOps(item, at.x, at.y));
          }
        });
        boxes = { ...boxes, ...final };
        write(ops);
        paintSoon();
      },
    });
  }

  function resizeFrom(event, item, side) {
    if (!item || !boxes[item.id]) return;
    const start = atBoard(event);
    const from = { ...boxes[item.id] };
    gesture = { boxes: {}, pointer: pointer(event) };
    let moved = false;
    let keep = false;
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        const dx = now.x - start.x;
        const dy = now.y - start.y;
        if (!moved && Math.hypot(dx, dy) * view.zoom < 2) return;
        moved = true;
        // Shift keeps the shape (not a text's: its height follows its lines).
        keep = next.shiftKey && item.kind !== "text";
        const box = B.resizedBox(from, item.kind === "text" ? side.replace(/[ns]/g, "") : side, dx, dy, keep);
        gesture.boxes[item.id] = box;
        // Only the side being dragged: its other size stays the page's own, so nothing reflows.
        const across = keep || side.includes("e") || side.includes("w");
        const down = item.kind !== "text" && (keep || side.includes("n") || side.includes("s"));
        toPage({
          type: "board-preview",
          layers: [{ id: item.id, translate: [box.x - from.x, box.y - from.y], width: across ? box.w : null, height: down ? box.h : null }],
        });
        paint();
      },
      end: () => {
        const box = gesture.boxes[item.id];
        gesture = null;
        if (!moved || !box) return paintSoon();
        // Only the sizes that were dragged are written: a bottom handle never
        // rounds the width, which in auto layout would reflow the layers inside.
        const across = keep || side.includes("e") || side.includes("w");
        const down = item.kind !== "text" && (keep || side.includes("n") || side.includes("s"));
        const add = [];
        const remove = [];
        const parent = item.parent ? byId(item.parent) : null;
        const direction = parent ? directionOf(parent) : null;
        const fixed = (axis) => {
          // In an auto layout frame, a dragged size is Fixed: no more Fill or Hug on that side.
          if (direction) remove.push(...B.sizeModeClasses(item.classes, axis, "fixed", direction).remove);
        };
        if (across) {
          add.push(`w-[${Math.round(box.w)}px]`);
          fixed("width");
          if (item.kind === "text") {
            add.push("whitespace-pre-wrap");
            if (item.classes.includes("whitespace-pre")) remove.push("whitespace-pre");
          }
        }
        if (down) {
          add.push(`h-[${Math.round(box.h)}px]`);
          fixed("height");
        }
        const ops = [{ type: "set_classes", node: item.id, add, remove }];
        if (box.x !== from.x || box.y !== from.y) {
          if (!item.parent) {
            const draft = placedDraft(item.id);
            ops.push({ type: "place", node: item.id, x: Math.round((draft?.x ?? 0) + box.x - from.x), y: Math.round((draft?.y ?? 0) + box.y - from.y) });
          } else if (boxes[item.parent]) {
            const at = B.clampInto(box, boxes[item.parent]);
            ops.push(...placeOps(item, at.x, at.y));
          }
        }
        boxes = { ...boxes, [item.id]: box };
        write(ops);
        paintSoon();
      },
    });
  }

  boardEl.addEventListener(
    "wheel",
    (event) => {
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : 1;
      if (event.ctrlKey || event.metaKey) {
        const at = pointer(event);
        const next = Math.min(4, Math.max(0.1, view.zoom * Math.exp(-event.deltaY * unit * 0.01)));
        view.x = at.x - ((at.x - view.x) * next) / view.zoom;
        view.y = at.y - ((at.y - view.y) * next) / view.zoom;
        view.zoom = next;
      } else {
        view.x -= event.deltaX * unit;
        view.y -= event.deltaY * unit;
      }
      paintSoon();
    },
    { passive: false },
  );
  // A trackpad pinch in the desktop app's web view: the board's, not the canvas's.
  let pinch = 1;
  for (const type of ["gesturestart", "gesturechange"]) {
    addEventListener(
      type,
      (event) => {
        if (!isOpen()) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        if (type === "gesturestart") pinch = view.zoom;
        else {
          view.zoom = Math.min(4, Math.max(0.1, pinch * event.scale));
          paintSoon();
        }
      },
      true,
    );
  }

  /* Undo and redo: the sketch's own while it's open, never the canvas's code edits. */
  // In the desktop app, ⌘Z goes to the Edit menu, which calls window.mergetrayUndo
  // (undo.rs). The canvas defines it after this script runs, so hold on to its
  // version and answer for the board while a sketch is open.
  let canvasUndo;
  Object.defineProperty(window, "mergetrayUndo", {
    configurable: true,
    get: () => (way) => {
      if (!isOpen()) return canvasUndo?.(way);
      if (editing || document.activeElement?.closest?.("input, textarea")) return document.execCommand(way);
      stepSketch(way);
    },
    set: (inner) => {
      canvasUndo = inner;
    },
  });

  /* The keyboard: the board's while it's open, so the canvas's own keys stay out. */
  const PANEL_KEYS = new Set(["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter", "Tab"]);
  addEventListener(
    "keydown",
    (event) => {
      drawShift?.(event);
      if (!isOpen() || document.getElementById("sketch-convert")) return;
      // The board's menu and the tool bar's have their own keys; Escape anywhere closes the board's first.
      if (boardMenu.contains(event.target) || event.target.closest?.(".tool-menu")) return;
      if (menuOpen() && event.key === "Escape") {
        event.preventDefault();
        event.stopImmediatePropagation();
        return closeBoardMenu();
      }
      if (!editing && event.target.closest?.("input, textarea, select")) return;
      if (!editing && event.target.closest?.("#layers, #properties") && PANEL_KEYS.has(event.key)) return;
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
      // ⇧⌘V: Paste into the selected frame.
      if (mod && event.shiftKey && !event.altKey && event.key.toLowerCase() === "v") {
        if (typingElsewhere()) return;
        event.preventDefault();
        return pasteInto();
      }
      if (mod && !event.altKey && !event.shiftKey && ["c", "x", "v", "d"].includes(event.key.toLowerCase())) {
        if (typingElsewhere()) return;
        const key = event.key.toLowerCase();
        // Paste waits a moment for the paste event, which brings the Mac's
        // clipboard; on a board with nothing to type in, the app's own does.
        if (key === "v") {
          clearTimeout(pasteWaiting);
          pasteWaiting = setTimeout(() => {
            pasteWaiting = 0;
            paste(null);
          }, 80);
          return;
        }
        event.preventDefault();
        clipboardKeyAt = performance.now();
        if (key === "c") return copySelection();
        if (key === "x") return cutSelection();
        return duplicateSelection();
      }
      if (mod && event.altKey && event.code === "KeyG") {
        event.preventDefault();
        return frameSelected();
      }
      if (mod && event.shiftKey && !event.altKey && event.code === "KeyG") {
        event.preventDefault();
        return removeFrame();
      }
      if (mod && !event.altKey && (event.code === "BracketRight" || event.code === "BracketLeft" || event.key === "]" || event.key === "[")) {
        event.preventDefault();
        return restackSelection(event.code === "BracketRight" || event.key === "]" ? "forward" : "backward");
      }
      if (mod && (event.key === "=" || event.key === "-" || event.key === "0")) {
        event.preventDefault();
        view.zoom = event.key === "0" ? 1 : Math.min(4, Math.max(0.1, view.zoom * (event.key === "=" ? 1.25 : 0.8)));
        return paintSoon();
      }
      if (mod || event.altKey) return;
      if (event.key === " ") {
        event.preventDefault();
        spacing = true;
        return drawTools();
      }
      if (event.key === "Escape") {
        if (tool !== "move") setTool("move");
        else select(null);
        return;
      }
      if ((event.key === "Backspace" || event.key === "Delete") && selected.length) {
        event.preventDefault();
        return deleteSelection();
      }
      if (event.key.startsWith("Arrow") && selected.length && !typingElsewhere()) {
        event.preventDefault();
        return nudgeSelection(event);
      }
      if (event.key === "Enter" && byId(selected[0])?.kind === "text") {
        event.preventDefault();
        return startEditing(selected[0], true);
      }
      // I: a color from the screen, for the selected layer (or the color picker that's open).
      if (event.key.toLowerCase() === "i" && (selected.some((id) => byId(id)) || document.getElementById("picker")?.hidden === false)) {
        event.preventDefault();
        // Why the screen couldn't be read shows with the sketch's actions when no picker is open to say it.
        return Promise.resolve(window.mergetrayCanvas?.eyedrop?.()).catch(showError);
      }
      const next = tools.toolFor(event);
      if (next) setTool(next);
    },
    true,
  );
  addEventListener("keydown", (event) => {
    if (isOpen()) event.stopImmediatePropagation();
  });
  addEventListener(
    "keyup",
    (event) => {
      drawShift?.(event);
      if (!isOpen()) return;
      if (event.key === " " && spacing) {
        event.preventDefault();
        spacing = false;
        drawTools();
      }
    },
    true,
  );
  addEventListener("resize", paintSoon);

  drawList();
  readSketches();
})();
