// Whether the canvas's side panels show: Screens, Design system and Layers on
// the left, the properties on the right. They start open and come and go
// together, with the Tools button in the bar, whatever the tool. Once the
// person closes them, they stay closed until Tools opens them again.
globalThis.createPanels = () => {
  let open = true;
  let closed = false; // by the person, with Tools
  return {
    shown: () => open,
    toggle() {
      open = !open;
      closed = !open;
    },
    selected() {
      if (!closed) open = true;
    },
  };
};

// Responsive is a real viewport: the room between the panels, its edges a
// gutter from theirs (or at the window's edge without one), at 100%. `left`
// and `right` are the room each panel takes from its edge of the window.
globalThis.responsiveFrame = ({ width, height, left, right, gutter }) => {
  const x = left ? left + gutter : 0;
  const end = right ? width - right - gutter : width;
  return { x, y: 0, width: Math.max(0, end - x), height };
};

// A fixed size keeps its own width: shrunk only to fit the room between the
// panels, and centered in it.
globalThis.fittedFrame = ({ width, height, left, right, frame: [wide, tall] }) => {
  const room = width - left - right;
  const zoom = Math.max(0.02, Math.min(1, (room - (left ? 64 : 96)) / wide, (height - 128) / tall));
  return { x: left + (room - wide * zoom) / 2, y: (height - tall * zoom) / 2, zoom };
};

// A layer row's actions, at its right end as in design tools: lock, then
// hide. They show on hover; one that's on stays showing, so a hidden or
// locked layer reads as one without pointing at it.
globalThis.layerActions = (row) =>
  [
    ["locked", "Lock", "Unlock"],
    ["hidden", "Hide", "Show"],
  ].map(([view, off, on]) => {
    const is = row?.[view] === true;
    return { view, on: is, label: is ? on : off, pinned: is };
  });

// The height the canvas tells the page in the frame to take: a screen's,
// while it shows a whole page, and otherwise none (the frame's own). A
// component's frame is its own size whatever the page setting.
globalThis.pinnedHeight = ({ full, component, screen }) => (full && !component ? screen : 0);

// Selection is Inspect's. With Navigate or the hand, the page is a page as in
// a browser: nothing is selected for it, and nothing stays selected.
globalThis.keepsSelection = (tool) => tool === "inspect";
// What's selected without a click: an open component's root, so its layers
// show, and only with Inspect.
globalThis.selectsOnLoad = ({ tool, component }) => globalThis.keepsSelection(tool) && Boolean(component);

// How far the wheel zooms the canvas, the same in every tool: with Control (a
// trackpad's pinch comes this way too) in fine steps, with Command (a mouse's
// wheel) in coarse ones. `null` for a plain scroll, which is the page's.
globalThis.wheelZoom = ({ deltaY, deltaMode, ctrlKey, metaKey, zoom }) => {
  if (!ctrlKey && !metaKey) return null;
  const unit = deltaMode === 1 ? 16 : 1;
  return zoom * Math.exp(-deltaY * unit * (ctrlKey ? 0.01 : 0.003));
};

// Where the canvas goes to show a selection: the part of `box` (in the page's
// pixels) the frame shows, as big as fits in the room between the panels with
// `padding` round it, but no bigger than `most`, and centered there. `top` and
// `bottom` are what the frame's name and the bar take. `null` when none of it
// is in the frame.
globalThis.selectionView = ({ box, frame: [width, tall], window: [wide, high], left, right, top, bottom, padding, most }) => {
  const from = { x: Math.max(0, box.x), y: Math.max(0, box.y) };
  const shown = { width: Math.min(width, box.x + box.width) - from.x, height: Math.min(tall, box.y + box.height) - from.y };
  if (shown.width <= 0 || shown.height <= 0) return null;
  const room = wide - left - right;
  const deep = high - top - bottom;
  const zoom = Math.max(0.02, Math.min(most, (room - padding * 2) / shown.width, (deep - padding * 2) / shown.height));
  return {
    zoom,
    x: left + room / 2 - (from.x + shown.width / 2) * zoom,
    y: top + deep / 2 - (from.y + shown.height / 2) * zoom,
  };
};
