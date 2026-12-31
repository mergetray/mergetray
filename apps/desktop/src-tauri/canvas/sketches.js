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
  const KINDS = { frame: "Frame", rect: "Rectangle", ellipse: "Ellipse", text: "Text", instance: "Instance" };
  const TOOLS = [
    ["move", "Move", "V"],
    ["frame", "Frame", "F"],
    ["rect", "Rectangle", "R"],
    ["ellipse", "Ellipse", "O"],
    ["text", "Text", "T"],
    ["hand", "Hand", "H"],
  ];
  const KEYS = Object.fromEntries(TOOLS.map(([tool, , key]) => [key.toLowerCase(), tool]));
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
    #rows .row.drop-into { box-shadow: inset 0 0 0 1.5px var(--on); border-radius: 6px; }
    #rows .row.drop-before { box-shadow: inset 0 2px 0 var(--on); }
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
    #board-marks .tip { padding: 2px 7px; border-radius: 4px; background: var(--panel); color: var(--text); border: 1px solid var(--line); font-size: 11px; white-space: nowrap; }
    #board-marks .editor { pointer-events: auto; outline: none; white-space: pre; cursor: text; -webkit-user-select: text; user-select: text; transform-origin: 0 0; }
    #board-note { position: fixed; left: 50%; top: 40%; transform: translate(-50%, -50%); max-width: 420px; padding: 14px 18px; border-radius: 10px;
      background: var(--panel); border: 1px solid var(--line); color: var(--text); font-size: 13px; line-height: 1.45; text-align: center; }
    #board-tools { position: fixed; z-index: 3; left: 50%; bottom: 16px; transform: translateX(-50%); display: flex; gap: 2px; padding: 5px;
      background: var(--panel); border: 1px solid var(--line); border-radius: 10px; box-shadow: 0 4px 16px rgb(0 0 0 / 0.15); }
    #board-tools button { min-height: 0; height: 28px; padding: 0 10px; font-size: 12px; border-color: transparent; }
    #board-tools button[aria-pressed="true"] { background: color-mix(in srgb, var(--on) 16%, transparent); }
    #board-tools kbd { margin-left: 4px; font: inherit; color: var(--quiet); }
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
  const toolbar = el("div", { id: "board-tools", role: "toolbar", hidden: true });
  toolbar.setAttribute("aria-label", "Sketch tools");
  for (const [name, label, key] of TOOLS) {
    const button = el("button", { type: "button", className: "button", title: `${label} (${key})` }, label, el("kbd", { textContent: key }));
    button.dataset.tool = name;
    toolbar.append(button);
  }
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
      // A layer we selected that the page hasn't rendered yet stays selected.
      if (!data.node && selected.length && pendingOf(selected[0])) return;
      if ((data.node ?? null) !== (selected[0] ?? null)) select(data.node ?? null, false, { fromBoard: true });
      return;
    }
    if (data.type === "mark" && data.mark === "over") {
      hovered = data.box?.node ?? null;
      return paintSoon();
    }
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
    if (editing?.waiting && boxes[editing.id]) startEditing(editing.id, editing.selectAll, editing.fresh);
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
    readSketches();
    if (isOpen()) loadPage();
  });

  /* Tools */
  function drawTools() {
    boardEl.className = [
      tool === "hand" && "hand",
      spacing && "spacing",
      ["frame", "rect", "ellipse"].includes(tool) && "drawing",
      tool === "text" && "texting",
    ]
      .filter(Boolean)
      .join(" ");
    for (const button of toolbar.children) button.setAttribute("aria-pressed", String(button.dataset.tool === tool));
  }
  function setTool(next) {
    finishEditing();
    tool = next;
    drawTools();
    boardEl.focus();
  }
  toolbar.addEventListener("click", (event) => {
    const button = event.target.closest("button[data-tool]");
    if (button) setTool(button.dataset.tool);
  });

  /* Layers: the normal list, showing the board's rows; dragging one moves the layer. */
  const rowsEl = $("rows");
  let layerDrag = null;
  const clearDrops = () => {
    for (const each of rowsEl?.querySelectorAll(".drop-into, .drop-before") ?? []) each.classList.remove("drop-into", "drop-before");
  };
  // Shift- or ⌘-click a row: that layer joins the selection, or leaves it.
  rowsEl?.addEventListener(
    "click",
    (event) => {
      const row = event.target.closest?.(".row");
      if (!isOpen() || !row?.dataset.node || !(event.shiftKey || event.metaKey) || event.target.closest(".acts, .turn")) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      select(row.dataset.node, true);
    },
    true,
  );
  rowsEl?.addEventListener("dragstart", (event) => {
    if (!isOpen()) return;
    layerDrag = event.target.closest?.(".row")?.dataset.node ?? null;
    if (layerDrag) event.dataTransfer?.setData("text/plain", layerDrag);
  });
  rowsEl?.addEventListener("dragover", (event) => {
    const row = event.target.closest?.(".row");
    if (!isOpen() || !row || !layerDrag || row.dataset.node === layerDrag) return;
    event.preventDefault();
    const target = byId(row.dataset.node);
    const middle = Math.abs(event.offsetY - row.offsetHeight / 2) < row.offsetHeight / 4;
    clearDrops();
    row.classList.add(target?.kind === "frame" && middle ? "drop-into" : "drop-before");
  });
  rowsEl?.addEventListener("dragleave", (event) => event.target.closest?.(".row")?.classList.remove("drop-into", "drop-before"));
  rowsEl?.addEventListener("dragend", () => {
    clearDrops();
    layerDrag = null;
  });
  rowsEl?.addEventListener("drop", (event) => {
    const row = event.target.closest?.(".row");
    if (!isOpen() || !row || !layerDrag) return;
    event.preventDefault();
    const into = row.classList.contains("drop-into");
    clearDrops();
    const moving = byId(layerDrag);
    const target = byId(row.dataset.node);
    layerDrag = null;
    if (!moving || !target || B.within(items, [moving.id]).has(target.id)) return;
    write([layerMove(moving, target, into)].filter(Boolean));
  });
  /** The move for a row dropped onto a frame's row, or before another row. */
  function layerMove(moving, target, into) {
    const parentId = into ? target.id : target.parent;
    const box = boxes[moving.id];
    if (!parentId) return { type: "move", node: moving.id, parent: null, index: null, x: Math.round(box?.x ?? 0), y: Math.round(box?.y ?? 0) };
    const parent = byId(parentId);
    const siblings = parent.children.filter((id) => id !== moving.id);
    // Rows show the top of the stack first, so "before" a row is after it in code.
    const index = into ? siblings.length : siblings.indexOf(target.id) + 1;
    const at = box && boxes[parentId] ? B.clampInto(box, boxes[parentId]) : { x: 0, y: 0 };
    return { type: "move", node: moving.id, parent: parentId, index, x: at.x, y: at.y };
  }

  function select(id, adding = false, { fromBoard = false } = {}) {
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
    for (const { node, name, after } of changes) {
      if (!node) continue;
      const now = steps.get(node) ?? {};
      now[name] = after ?? null;
      steps.set(node, now);
    }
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
      const loose = chosen.every((item) => !item.parent && boxes[item.id]);
      const framing = el("button", { type: "button", className: "button", textContent: "Frame selection", disabled: !loose, title: "⌥⌘G" });
      framing.addEventListener("click", frameSelected);
      buttons.append(framing);
      if (!loose) parts.push(el("p", { textContent: "Frame selection frames layers on the board itself." }));
    }
    // Convert is for a frame.
    if (chosen.length === 1 && chosen[0].kind === "frame") {
      const convert = el("button", { type: "button", className: "button", textContent: "Convert to component" });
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
  async function pasteLayers(record, { duplicate = false } = {}) {
    if (!record?.layers?.length) return;
    const ops = B.pastePlan({ layers: record.layers, selected, items, boxes, sketchId: openId, center: viewMiddle(), duplicate });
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
  async function frameSelected() {
    const chosen = selected.map(byId).filter((item) => item && !item.parent && boxes[item.id]);
    if (chosen.length < 1) return;
    framed += 1;
    const name = `Frame ${items.filter((item) => item.kind === "frame").length + framed}`;
    const created = await write(B.frameSelection(chosen.map((item) => ({ id: item.id, box: boxes[item.id] })), name));
    if (created?.[0]) select(created[0]);
    return created?.[0] ?? null;
  }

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
    const font = fonts[id] ?? {};
    editing = { id, before: item?.text ?? "", fresh };
    selected = [id];
    editor?.remove();
    editor = el("div", { className: "editor", contentEditable: "plaintext-only", spellcheck: false, textContent: item?.text ?? "" });
    Object.assign(editor.style, {
      font: `${font.weight ?? 400} ${font.size ?? "16px"} / ${font.lineHeight ?? "normal"} ${font.family ?? "system-ui"}`,
      letterSpacing: font.letterSpacing ?? "normal",
      color: font.color ?? "#111",
      textAlign: font.align ?? "left",
      whiteSpace: font.whiteSpace ?? "pre",
      minWidth: `${box.w}px`,
      width: font.whiteSpace === "pre-wrap" ? `${box.w}px` : "auto",
      minHeight: `${box.h}px`,
    });
    marks.append(editor);
    toPage({ type: "board-preview", layers: [{ id, hidden: true }] });
    placeEditor();
    editor.focus();
    const range = document.createRange();
    range.selectNodeContents(editor);
    if (!selectAll) range.collapse(false);
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    paintSoon();
  }
  function finishEditing() {
    if (!editing) return;
    const done = editing;
    editing = null;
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
    const at = atBoard(event);
    const handle = event.target.closest?.(".handle");
    if (handle && selected.length === 1) return resizeFrom(event, byId(selected[0]), handle.dataset.side);
    if (handle && selected.length > 1) return resizeMany(event, handle.dataset.side);
    if (tool === "move") {
      const label = event.target.closest?.(".label");
      const id = label?.dataset.id ?? B.hitTest(items, at);
      // On the empty board: a marquee selects what it touches.
      if (!id) return marqueeFrom(event, at);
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
    const next = tool === "move" && pageState === "ready" ? B.hitTest(items, atBoard(event)) : null;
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
    const boxFor = (now) => {
      let box = B.drawnBox(start, now, kind === "text" ? "rect" : kind);
      if (kind === "text") box = box.w >= 24 && Math.abs(now.x - start.x) >= 8 ? { ...box, h: 22 } : { x: Math.round(start.x), y: Math.round(start.y), w: 0, h: 22 };
      return box;
    };
    const show = (box, extra = {}) => {
      const classes = B.newClasses(kind, box);
      toPage({ type: "board-standin", key, box, tag, classes, text, style: { ...B.standInStyle(classes), ...extra } });
    };
    let drawn = false;
    gesture = { drawing: true, pointer: pointer(event) };
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        if (!drawn && Math.hypot(now.x - start.x, now.y - start.y) * view.zoom < 4) return;
        drawn = true;
        gesture.pointer = pointer(next);
        const box = boxFor(now);
        gesture.boxes = { [key]: box };
        // Outlined as it's drawn: it's the selection already.
        selected = [key];
        show(box);
        paint();
      },
      end: (last) => {
        gesture = null;
        let box = boxFor(atBoard(last));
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
  function moveFrom(event, start) {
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
        layers.push({ id: item.id, translate: [box.x - from.x, box.y - from.y], ...(first ? { lift: true } : {}) });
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
              plan = { kind: "into", parent: target, index: null, x: at.x, y: at.y };
            }
          } else if (one.parent) {
            leaving();
            gesture.tip = "Let go to put it on the board";
            plan = { kind: "board" };
          }
        } else {
          if (target && target !== one.parent && !gesture.tip) gesture.tip = "Hold ⌥ to put inside";
          // In an auto layout frame, a plain drag reorders.
          if (parentAuto && boxes[parent.id]) intoAuto(parent, parentAuto);
        }
      }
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
        if (!moved) return paintSoon();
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
          ops.push({ type: "move", node: one.id, parent: null, index: null, x: Math.round(box.x), y: Math.round(box.y) });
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
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        const dx = now.x - start.x;
        const dy = now.y - start.y;
        if (!moved && Math.hypot(dx, dy) * view.zoom < 2) return;
        moved = true;
        const to = { ...from };
        if (side.includes("e")) to.w = Math.max(1, from.w + dx);
        if (side.includes("w")) {
          to.w = Math.max(1, from.w - dx);
          to.x = from.x + from.w - to.w;
        }
        if (side.includes("s")) to.h = Math.max(1, from.h + dy);
        if (side.includes("n")) {
          to.h = Math.max(1, from.h - dy);
          to.y = from.y + from.h - to.h;
        }
        const scaled = B.scaleBoxes(starts, from, to);
        const across = side.includes("e") || side.includes("w");
        const down = side.includes("n") || side.includes("s");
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
        const across = side.includes("e") || side.includes("w");
        const down = side.includes("n") || side.includes("s");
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
    follow(event, {
      move: (next) => {
        const now = atBoard(next);
        const dx = now.x - start.x;
        const dy = now.y - start.y;
        if (!moved && Math.hypot(dx, dy) * view.zoom < 2) return;
        moved = true;
        const box = { ...from };
        if (side.includes("e")) box.w = Math.max(1, from.w + dx);
        if (side.includes("w")) {
          box.w = Math.max(1, from.w - dx);
          box.x = from.x + from.w - box.w;
        }
        if (item.kind !== "text") {
          if (side.includes("s")) box.h = Math.max(1, from.h + dy);
          if (side.includes("n")) {
            box.h = Math.max(1, from.h - dy);
            box.y = from.y + from.h - box.h;
          }
        }
        gesture.boxes[item.id] = box;
        // Only the side being dragged: its other size stays the page's own, so nothing reflows.
        const across = side.includes("e") || side.includes("w");
        const down = item.kind !== "text" && (side.includes("n") || side.includes("s"));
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
        const across = side.includes("e") || side.includes("w");
        const down = item.kind !== "text" && (side.includes("n") || side.includes("s"));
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
      if (!isOpen() || document.getElementById("sketch-convert")) return;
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
        const gone = selected.filter((id) => byId(id));
        // A layer inside another going too goes with it.
        const tops = gone.filter((id) => !gone.some((other) => other !== id && B.within(items, [other]).has(id)));
        selected = [];
        // Gone at once; back if the write fails.
        toPage({ type: "board-preview", layers: tops.map((id) => ({ id, hidden: true })) });
        drawActions();
        return write(tops.map((id) => ({ type: "delete", node: id })));
      }
      if (event.key.startsWith("Arrow") && selected.length && !typingElsewhere()) {
        event.preventDefault();
        return nudgeSelection(event);
      }
      if (event.key === "Enter" && byId(selected[0])?.kind === "text") {
        event.preventDefault();
        return startEditing(selected[0], true);
      }
      const next = KEYS[event.key.toLowerCase()];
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
