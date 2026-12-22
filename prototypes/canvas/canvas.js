const SUBJECTS = {
  site: { url: "http://127.0.0.1:1432/", names: ["Current", "Split", "Editorial"] },
  app: { url: "http://127.0.0.1:1431/", names: ["Current", "Compact", "Soft"] },
};
const VIEWPORTS = { desktop: [1280, 800], tablet: [768, 1024], mobile: [390, 844] };
const IDS = ["a", "b", "c"];
const GAP = 80;

const $ = (id) => document.getElementById(id);
const space = $("space");
const world = $("world");

// Settings live in the address, so a reload (or another window) keeps them.
const defaults = { subject: "site", viewport: "desktop", layout: "side", top: "b", under: "a", fade: "100", full: "" };
const saved = Object.fromEntries(new URLSearchParams(location.hash.slice(1)));
const state = { ...defaults, ...saved };
const allowed = { subject: Object.keys(SUBJECTS), viewport: Object.keys(VIEWPORTS), layout: ["side", "stack"], top: IDS, under: IDS };
for (const [key, values] of Object.entries(allowed)) if (!values.includes(state[key])) state[key] = defaults[key];

const view = { x: 0, y: 0, zoom: 1 };
let active = null;
let lead = null; // the page last used; the others go where it goes
let peeking = false;
let zooming = false; // while Z is held
let fitted = true; // until the person moves the canvas themselves
const heights = {}; // each page's full height, as it reports it
let spot = null; // where the pages were last scrolled to together

const frames = IDS.map((id) => {
  const box = document.createElement("div");
  box.className = "frame";
  const name = document.createElement("div");
  name.className = "name";
  const page = document.createElement("iframe");
  page.name = `mergetray-variant:${id}`;
  page.title = `Variant ${id.toUpperCase()}`;
  page.inert = true;
  const shield = document.createElement("div");
  shield.className = "shield";
  shield.addEventListener("dblclick", () => enter(id));
  box.append(name, page, shield);
  world.append(box);
  return { id, box, name, page };
});
const frameOf = (id) => frames.find((frame) => frame.id === id);

for (const set of ["top", "under"])
  document.querySelector(`[data-set="${set}"]`).append(
    ...IDS.map((id) => Object.assign(document.createElement("button"), { type: "button", value: id, textContent: id.toUpperCase() })),
  );

function load() {
  leave();
  lead = null;
  spot = null;
  frames.forEach(({ id, name, page }, index) => {
    const label = document.createElement("b");
    label.textContent = id.toUpperCase();
    name.replaceChildren(label, ` ${SUBJECTS[state.subject].names[index]}`);
    page.src = SUBJECTS[state.subject].url;
  });
}

const heightOf = (id) => {
  const screen = VIEWPORTS[state.viewport][1];
  return state.full ? Math.max(screen, heights[id] ?? 0) : screen;
};
const tellFull = (page) =>
  page.contentWindow.postMessage(
    { canvas: true, type: "full", height: state.full ? VIEWPORTS[state.viewport][1] : 0 },
    "*",
  );

function draw() {
  const [width] = VIEWPORTS[state.viewport];
  const stacked = state.layout === "stack";
  const difference = $("difference").checked;
  world.classList.toggle("stacked", stacked);
  frames.forEach(({ id, box }, index) => {
    const isTop = stacked && id === state.top;
    const isUnder = stacked && id === state.under && id !== state.top;
    box.style.width = `${width}px`;
    box.style.height = `${heightOf(id)}px`;
    box.style.transform = `translateX(${stacked ? 0 : index * (width + GAP)}px)`;
    box.style.zIndex = isTop ? "2" : isUnder ? "1" : "0";
    box.style.visibility = !stacked || (isTop && !peeking) || isUnder ? "visible" : "hidden";
    box.style.opacity = isTop && !difference ? String(Number(state.fade) / 100) : "1";
    box.style.mixBlendMode = isTop && difference ? "difference" : "normal";
    box.classList.toggle("active", id === active);
  });
  for (const button of document.querySelectorAll("[data-set] button"))
    button.setAttribute("aria-pressed", String(state[button.parentElement.dataset.set] === button.value));
  $("full").checked = Boolean(state.full);
  $("subject").value = state.subject;
  $("fade").value = state.fade;
  $("fade").disabled = difference;
  $("stack-bar").hidden = !stacked;
  $("hint").textContent = active
    ? `Using ${active.toUpperCase()}. Press Esc or click outside it to go back.`
    : stacked
      ? "Hold X to flip. Press 1, 2 or 3 to change the top one. Double-click to use it."
      : "Drag or scroll to move, hold Z and click to zoom (add Option to zoom out), double-click a page to use it.";
  history.replaceState(null, "", `#${new URLSearchParams(state)}`);
}

function place(glide = false) {
  world.classList.toggle("glide", glide);
  world.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
  world.style.setProperty("--zoom", view.zoom);
  $("fit").textContent = `${Math.round(view.zoom * 100)}%`;
}
function fit(glide = true) {
  const [width] = VIEWPORTS[state.viewport];
  const stacked = state.layout === "stack";
  const shown = stacked ? [state.top, state.under] : IDS;
  const height = Math.max(...shown.map(heightOf));
  fitted = true;
  const total = stacked ? width : width * frames.length + GAP * (frames.length - 1);
  const above = $("bar").offsetHeight + 48;
  const below = stacked ? $("stack-bar").offsetHeight + 60 : 48;
  const room = innerHeight - above - below;
  view.zoom = Math.max(0.02, Math.min(1, (innerWidth - 64) / total, room / height));
  view.x = (innerWidth - total * view.zoom) / 2;
  view.y = above + (room - height * view.zoom) / 2;
  place(glide);
}
function zoomAt(x, y, zoom, glide = false) {
  const next = Math.min(4, Math.max(0.02, zoom));
  fitted = false;
  view.x = x - ((x - view.x) * next) / view.zoom;
  view.y = y - ((y - view.y) * next) / view.zoom;
  view.zoom = next;
  place(glide);
}

function enter(id) {
  active = id;
  lead = id;
  for (const frame of frames) frame.page.inert = frame.id !== id;
  draw();
  frameOf(id).page.focus();
}
function leave() {
  active = null;
  for (const frame of frames) frame.page.inert = true;
  window.focus();
  draw();
}
function set(key, value) {
  if (key === "top" && value === state.under) state.under = state.top;
  if (key === "under" && value === state.top) state.top = state.under;
  state[key] = value;
  if (key !== "fade") active = null;
  if (key === "subject") load();
  else if (key !== "fade") leave();
  draw();
  if (key === "viewport" || key === "full") {
    for (const id of IDS) delete heights[id]; // measured again at the new size
    for (const { page } of frames) tellFull(page);
    draw();
  }
  if (key === "viewport" || key === "layout" || key === "full") fit();
  // A new size moves every page's sections, each by a different amount.
  if (key === "viewport" && spot && $("sync-scroll").checked)
    for (const wait of [150, 600])
      setTimeout(() => frames.forEach(({ page }) => page.contentWindow.postMessage(spot, "*")), wait);
}

/* Moving around */
function pan(x, y) {
  fitted = false;
  view.x -= x;
  view.y -= y;
  place();
}
space.addEventListener(
  "wheel",
  (event) => {
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : 1;
    if (event.ctrlKey || event.metaKey)
      zoomAt(event.clientX, event.clientY, view.zoom * Math.exp(-event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.003)));
    else {
      pan(event.deltaX * unit, event.deltaY * unit);
    }
  },
  { passive: false },
);
// The desktop app's web view reports a trackpad pinch this way, not as a wheel.
let pinch = 1;
space.addEventListener("gesturestart", (event) => {
  event.preventDefault();
  pinch = view.zoom;
});
space.addEventListener("gesturechange", (event) => {
  event.preventDefault();
  zoomAt(event.clientX, event.clientY, pinch * event.scale);
});
space.addEventListener("pointerdown", (event) => {
  if (event.button > 1) return;
  if (active && !zooming) leave();
  const from = { x: event.clientX - view.x, y: event.clientY - view.y };
  const start = { x: event.clientX, y: event.clientY };
  let moving = false;
  const move = (next) => {
    // Wait for a real drag, so a double-click still reaches the page under it.
    if (!moving && Math.hypot(next.clientX - start.x, next.clientY - start.y) < 4) return;
    if (!moving) space.setPointerCapture(event.pointerId);
    moving = true;
    fitted = false;
    space.classList.add("panning");
    view.x = next.clientX - from.x;
    view.y = next.clientY - from.y;
    place();
  };
  const stop = (end) => {
    if (zooming && !moving && end.type === "pointerup" && event.button === 0)
      zoomAt(end.clientX, end.clientY, view.zoom * (end.altKey ? 1 / 1.5 : 1.5), true);
    space.classList.remove("panning");
    space.removeEventListener("pointermove", move);
    space.removeEventListener("pointerup", stop);
    space.removeEventListener("pointercancel", stop);
  };
  space.addEventListener("pointermove", move);
  space.addEventListener("pointerup", stop);
  space.addEventListener("pointercancel", stop);
});

/* Controls */
document.addEventListener("click", (event) => {
  const button = event.target.closest("[data-set] button");
  if (button) set(button.parentElement.dataset.set, button.value);
});
$("bar").addEventListener("submit", (event) => event.preventDefault());
$("subject").addEventListener("change", (event) => set("subject", event.target.value));
$("full").addEventListener("change", (event) => set("full", event.target.checked ? "1" : ""));
$("fade").addEventListener("input", (event) => set("fade", event.target.value));
$("difference").addEventListener("change", draw);
$("in").addEventListener("click", () => zoomAt(innerWidth / 2, innerHeight / 2, view.zoom * 1.25, true));
$("out").addEventListener("click", () => zoomAt(innerWidth / 2, innerHeight / 2, view.zoom / 1.25, true));
$("fit").addEventListener("click", () => fit());
// Z: zoom in where you click. Z and Option: zoom out.
function loupe(on, out) {
  if (zooming !== on) {
    zooming = on;
    $("loupe").hidden = !on;
  }
  $("loupe").classList.toggle("out", out);
}
// Keep the keyboard where it is, so letting go of Z is still noticed.
$("loupe").addEventListener("mousedown", (event) => event.preventDefault());
const zoomKey = (event) => {
  const down = event.type === "keydown";
  // By position on the keyboard: Option turns a Z into another character.
  if (event.code === "KeyZ") {
    if (down && (event.metaKey || event.ctrlKey)) return;
    loupe(down, event.altKey);
  } else if (event.key === "Alt" && zooming) loupe(true, event.altKey);
  else return;
  event.preventDefault();
};
addEventListener("keydown", zoomKey);
addEventListener("keyup", zoomKey);
addEventListener("blur", () => loupe(false, false));
const peek = (on) => {
  if (peeking === on) return;
  peeking = on;
  draw();
};
addEventListener("keydown", (event) => {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  if (event.key === "Escape") leave();
  else if (event.key === "0") fit();
  else if (state.layout !== "stack") return;
  else if (event.key.toLowerCase() === "x") peek(true);
  else if (IDS[Number(event.key) - 1]) set("top", IDS[Number(event.key) - 1]);
});
addEventListener("keyup", (event) => event.key.toLowerCase() === "x" && peek(false));
addEventListener("blur", () => peek(false));
addEventListener("resize", () => fit(false));

/* Keeping the pages in step */
addEventListener("message", ({ source, data }) => {
  const from = frames.find((frame) => frame.page.contentWindow === source);
  if (!from || data?.canvas !== true) return;
  if (data.type === "leave") return leave();
  if (data.type === "ready") return tellFull(from.page);
  if (data.type === "zoom-key") return from.id === active ? loupe(data.on, data.out) : undefined;
  if (data.type === "route") {
    if (from.id !== lead) return;
    spot = null;
    for (const { id, page } of frames)
      if (id !== lead) page.contentWindow.postMessage({ canvas: true, type: "go", route: data.route }, "*");
    return;
  }
  if (data.type === "pan") return pan(data.x, data.y);
  if (data.type === "height") {
    if (heights[from.id] === data.height) return;
    heights[from.id] = data.height;
    draw();
    if (state.full && fitted) fit();
    return;
  }
  // Only the page in use leads; the others follow.
  if (from.id !== active) return;
  if (data.type === "scroll" && !$("sync-scroll").checked) return;
  if (data.type === "click" && !$("sync-clicks").checked) return;
  if (data.type === "scroll" && !data.path) spot = data;
  for (const frame of frames) if (frame !== from) frame.page.contentWindow.postMessage(data, "*");
});

load();
fit(false);
