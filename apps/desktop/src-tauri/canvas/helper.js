// The preview view runs this in every page and frame before the page's own
// scripts. It acts only in the canvas's frame, where it tells the canvas what
// the page is doing. Nothing is added to the person's code.
(() => {
  const CANVAS_PORT = "{{canvas port}}";
  // The page's own scripts can post to the canvas too, and can replace
  // `window.parent`; this key, which they can't read, says it's the helper.
  // Anything on this Mac can reach the canvas's port, so the canvas sends the
  // key with what it asks of the app, and the canvas page doesn't carry it.
  const KEY = "{{canvas key}}";
  const isCanvas = ({ protocol, hostname, port }) =>
    protocol === "http:" && (hostname === "127.0.0.1" || /(^|\.)localhost$/.test(hostname)) && port === CANVAS_PORT;
  if (window.parent === window) {
    // The canvas itself, on its port here. Its page is another site, so the
    // page's scripts can't read this.
    if (isCanvas(location)) Object.defineProperty(window, "mergetrayCanvasKey", { value: KEY });
    return;
  }
  if (window.name !== "mergetray-canvas") return;
  // The frame's empty start, or the browser's own error page, isn't the page.
  if (location.protocol !== "http:" && location.protocol !== "https:") return;
  // Another site can put a page in a frame with this name too. It must not be
  // able to read the page or change it, so only MergeTray's own canvas counts.
  const canvas = window.parent === window.top ? location.ancestorOrigins?.[0] : "";
  if (!isCanvas(new URL(canvas || "about:blank"))) return;
  const parent = window.parent;
  const tell = (message) => parent.postMessage({ ...message, canvas: true, key: KEY }, canvas);
  const root = document.documentElement;

  // Hold Z to zoom the canvas. While this page has the keyboard, pass it on.
  const typing = (element) =>
    element instanceof HTMLElement &&
    (element.isContentEditable || element.matches("input, textarea, select"));
  let holding = false;
  const zoomKey = (event) => {
    const down = event.type === "keydown";
    if (event.code === "KeyZ") {
      if (down && (event.metaKey || event.ctrlKey || typing(event.target))) return;
      if (!down && !holding) return;
      holding = down;
    } else if (event.key !== "Alt" || !holding) return;
    event.preventDefault();
    tell({ type: "zoom-key", on: holding, out: event.altKey });
  };
  window.addEventListener("keydown", zoomKey, true);
  window.addEventListener("keyup", zoomKey, true);
  window.addEventListener("blur", () => {
    if (holding) tell({ type: "zoom-key", on: false, out: false });
    holding = false;
  });
  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented) return;
    // The canvas's other zoom keys.
    const to =
      event.metaKey && !event.ctrlKey && !event.altKey
        ? { "=": "in", "+": "in", "-": "out", _: "out", 0: "1" }[event.key]
        : event.shiftKey && !typing(event.target) && { Digit1: "fit", Digit2: "selection" }[event.code];
    if (!to) return;
    event.preventDefault();
    tell({ type: "zoom", to });
  });
  window.addEventListener("keydown", (event) => {
    // Let the page use Esc first, to close its own menus and dialogs.
    if (event.defaultPrevented) return;
    if (event.key === "Escape") return tell({ type: "leave" });
    // The canvas's other tools.
    const tool = { v: "inspect", h: "hand" }[event.key];
    if (!tool || event.metaKey || event.ctrlKey || event.altKey || event.repeat) return;
    if (!typing(event.target)) tell({ type: "tool", tool });
  });

  // Inspect lets the mouse through to this page while Shift is held. Shift is
  // only for the canvas then: the page gets plain clicks, or a link would open
  // a new window and text would be selected.
  let using = false;
  const unused = () => {
    if (using) tell({ type: "shift-up" });
  };
  window.addEventListener("keyup", (event) => event.key === "Shift" && unused(), true);
  window.addEventListener("blur", unused);
  window.addEventListener("mousemove", (event) => event.shiftKey || unused(), { capture: true, passive: true });
  for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup"])
    window.addEventListener(
      type,
      (event) => {
        if (!using || !event.shiftKey) return;
        Object.defineProperty(event, "shiftKey", { value: false });
        if (type === "mousedown" && !typing(event.target)) getSelection()?.removeAllRanges();
      },
      true,
    );
  window.addEventListener(
    "click",
    (event) => {
      if (!using || !event.isTrusted || !event.shiftKey || event.button !== 0) return;
      const target = event.composedPath()[0];
      const { detail, clientX, clientY, screenX, screenY, altKey, ctrlKey, metaKey } = event;
      event.preventDefault();
      event.stopImmediatePropagation();
      // After this click is over: calling it off puts a checkbox back as it was.
      setTimeout(() =>
        target.dispatchEvent(
          new MouseEvent("click", {
            bubbles: true, cancelable: true, composed: true, view: window,
            detail, clientX, clientY, screenX, screenY, altKey, ctrlKey, metaKey,
          }),
        ),
      );
    },
    true,
  );

  // Full page: the frame grows to the page's height. Anything sized to the
  // window (100vh) would grow with it, so those sizes come from a variable
  // that full page pins to a normal screen's height.
  const realHeight = Object.getOwnPropertyDescriptor(window, "innerHeight");
  // What the canvas sets on the page's root: the screen height full page
  // pretends, and the color scheme. In a style element of the helper's own,
  // not the root's style attribute, which the page's framework owns: React
  // won't patch up a root that changed before it hydrated.
  const onRoot = { full: 0, scheme: "" };
  let rootStyle = null;
  const styleRoot = () => {
    const rules = [];
    if (onRoot.full) rules.push(`--canvas-vh: ${onRoot.full / 100}px`, `height: ${onRoot.full}px !important`);
    if (onRoot.scheme) rules.push(`color-scheme: ${onRoot.scheme} !important`);
    if (!rules.length && !rootStyle) return;
    rootStyle ??= document.createElement("style");
    rootStyle.textContent = rules.length ? `html:root { ${rules.join("; ")} }` : "";
    if (!rootStyle.isConnected) (document.head ?? root).append(rootStyle);
  };
  // Hidden and locked layers: the canvas's view of the page, not edits. An
  // attribute of its own marks each, styled from a style element of its own,
  // so the element's style attribute (where edits are read from) is untouched.
  // Locked ones let the pointer through, so picking on the canvas skips them.
  let viewStyle = null;
  const VIEWS = { hidden: "data-mergetray-hidden", locked: "data-mergetray-locked" };
  const setView = (element, view, on) => {
    if (!viewStyle) {
      viewStyle = document.createElement("style");
      viewStyle.textContent =
        "[data-mergetray-hidden], [data-mergetray-hidden] * { visibility: hidden !important; }\n" +
        "[data-mergetray-locked], [data-mergetray-locked] * { pointer-events: none !important; }";
    }
    if (!viewStyle.isConnected) (document.head ?? root).append(viewStyle);
    element.toggleAttribute(VIEWS[view], on);
  };
  // Where a token page's value is used on this screen: every element whose
  // computed style has it, outlined for a few seconds. Like hiding, an
  // attribute of its own, styled from a style element of its own.
  let tokenStyle = null;
  let tokenTimer = 0;
  const TOKEN_PROPERTIES = {
    colour: ["color", "background-color", "border-top-color", "border-right-color", "border-bottom-color", "border-left-color", "outline-color", "fill", "stroke"],
    spacing: ["padding-top", "padding-right", "padding-bottom", "padding-left", "margin-top", "margin-right", "margin-bottom", "margin-left", "row-gap", "column-gap"],
    radius: ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"],
    shadow: ["box-shadow"],
    family: ["font-family"],
    size: ["font-size"],
    weight: ["font-weight"],
    leading: ["line-height"],
    tracking: ["letter-spacing"],
  };
  // A computed colour, `rgb(…)`, as the core writes one: `#rrggbb`, with alpha when not opaque.
  const hexOf = (text) => {
    const found = /^rgba?\(([^)]+)\)$/.exec(text.trim());
    if (!found) return text.trim().toLowerCase();
    const [r = 0, g = 0, b = 0, a = 1] = found[1].split(/[\s,/]+/).filter(Boolean).map(Number);
    const hex = (n) => Math.round(Math.min(255, Math.max(0, n))).toString(16).padStart(2, "0");
    return `#${hex(r)}${hex(g)}${hex(b)}${a < 1 ? hex(a * 255) : ""}`;
  };
  const lengthsOf = (text) => [...text.replace(/[a-z]+\([^)]*\)/gi, " ").matchAll(/-?\d*\.?\d+(?:px)?/g)].map((each) => parseFloat(each[0]));
  const plainFamily = (text) => text.replace(/["']/g, "").replace(/\s*,\s*/g, ",").trim().toLowerCase();
  const usesValue = (style, property, category, kind, value) => {
    const computed = style.getPropertyValue(property);
    if (!computed) return false;
    if (category === "colour") return hexOf(computed) === value.toLowerCase();
    if (category === "shadow") {
      if (computed === "none") return false;
      const [one, other] = [lengthsOf(computed), lengthsOf(value)];
      return other.length > 0 && other.every((length, at) => Math.abs((one[at] ?? 0) - length) < 0.5);
    }
    if (kind === "family") return plainFamily(computed) === plainFamily(value);
    if (kind === "weight") return computed === value;
    const size = parseFloat(style.fontSize) || 16;
    const wanted = value.endsWith("em") ? parseFloat(value) * size : /^-?[\d.]+$/.test(value) ? parseFloat(value) * size : parseFloat(value);
    return Math.abs(parseFloat(computed) - wanted) < 0.5;
  };
  const MOST_HIGHLIGHTED = 5000;
  const highlight = ({ category, kind, value }) => {
    clearTimeout(tokenTimer);
    for (const element of document.querySelectorAll("[data-mergetray-token]")) element.removeAttribute("data-mergetray-token");
    const properties = TOKEN_PROPERTIES[category === "typography" ? kind : category] ?? [];
    if (!properties.length || typeof value !== "string") return 0;
    if (!tokenStyle) {
      tokenStyle = document.createElement("style");
      tokenStyle.textContent = "[data-mergetray-token] { outline: 2px solid #f97316 !important; outline-offset: 1px !important; }";
    }
    if (!tokenStyle.isConnected) (document.head ?? root).append(tokenStyle);
    let found = 0;
    const every = [...(document.body?.querySelectorAll("*") ?? [])].slice(0, MOST_HIGHLIGHTED);
    for (const element of every) {
      const style = getComputedStyle(element);
      if (!properties.some((property) => usesValue(style, property, category, kind, value))) continue;
      element.setAttribute("data-mergetray-token", "");
      found += 1;
    }
    document.querySelector("[data-mergetray-token]")?.scrollIntoView({ block: "center", behavior: "instant" });
    tokenTimer = setTimeout(() => {
      for (const element of document.querySelectorAll("[data-mergetray-token]")) element.removeAttribute("data-mergetray-token");
    }, 4000);
    return found;
  };
  let full = 0; // the screen height to pretend, or 0 while off
  const pinned = new WeakSet();
  const pinSizes = () => {
    for (const sheet of document.styleSheets) {
      if (pinned.has(sheet)) continue;
      try {
        [...sheet.cssRules].forEach((rule, index) => {
          if (rule instanceof CSSImportRule) return;
          const text = rule.cssText.replace(
            /(\d*\.?\d+)[sld]?vh\b/g,
            "calc($1 * var(--canvas-vh, 1vh))",
          );
          if (text === rule.cssText) return;
          sheet.deleteRule(index);
          sheet.insertRule(text, index);
        });
        pinned.add(sheet);
      } catch {
        // Another site's stylesheet (fonts); it can't be read.
      }
    }
  };
  // A dev server swaps a stylesheet in after each edit. Pin the new one before
  // it's ever drawn, or a frame shows it with the sizes full page avoids.
  let pinUntil = 0;
  const keepPinned = () => {
    if (!full) return;
    const running = pinUntil > 0;
    pinUntil = performance.now() + 3000;
    pinSizes();
    if (running) return;
    const each = () => {
      if (full) pinSizes();
      if (full && performance.now() < pinUntil) requestAnimationFrame(each);
      else pinUntil = 0;
    };
    requestAnimationFrame(each);
  };
  new MutationObserver(keepPinned).observe(document, { childList: true, subtree: true });
  // Both run before the page's own listeners.
  document.addEventListener("load", ({ target }) => target instanceof HTMLLinkElement && keepPinned(), true);
  // The frame growing with the page isn't the window changing size: in full
  // page the window's height is pinned, so the page needn't redraw for it.
  let windowSize = "";
  window.addEventListener(
    "resize",
    (event) => {
      const now = `${window.innerWidth}x${window.innerHeight}`;
      if (full && now === windowSize) event.stopImmediatePropagation();
      windowSize = now;
    },
    true,
  );
  const measure = () => {
    if (!full || !document.body) return;
    // Near the top of the page only: some apps give the body a fixed height
    // and let its contents run past it.
    const parts = document.body.querySelectorAll(":scope > *, :scope > * > *");
    let bottom = document.body.getBoundingClientRect().bottom;
    for (const part of parts) {
      const box = part.getBoundingClientRect();
      if (box.height > 0 && box.bottom > bottom && getComputedStyle(part).position !== "fixed")
        bottom = box.bottom;
    }
    tell({ type: "height", height: Math.ceil(Math.max(full, bottom + window.scrollY)) });
  };
  const setFull = (height) => {
    if (height === full && !height) return;
    full = height;
    if (full) {
      pinSizes();
      // Sizes in % of the window too, or a page that fills it never shrinks.
      onRoot.full = full;
      styleRoot();
      Object.defineProperty(window, "innerHeight", { configurable: true, get: () => full });
    } else {
      onRoot.full = 0;
      styleRoot();
      if (realHeight) Object.defineProperty(window, "innerHeight", realHeight);
    }
    window.dispatchEvent(new Event("resize"));
    measure();
  };
  window.addEventListener("load", () => {
    if (full) pinSizes();
    const sizes = new ResizeObserver(measure);
    const watch = () => {
      sizes.observe(document.body);
      for (const part of document.body.querySelectorAll(":scope > *, :scope > * > *"))
        sizes.observe(part);
    };
    watch();
    // Going to another page often swaps the contents without a reload.
    let waiting = false;
    new MutationObserver(() => {
      if (waiting || !full) return;
      waiting = true;
      requestAnimationFrame(() => {
        waiting = false;
        pinSizes();
        watch();
        measure();
      });
    }).observe(document.body, { childList: true, subtree: true });
    measure();
  });

  // Which pointer this page shows; the canvas passes it on (see tellCursor).
  const overText = (x, y) => {
    const range = document.caretRangeFromPoint?.(x, y);
    if (range?.startContainer.nodeType !== Node.TEXT_NODE) return false;
    range.selectNodeContents(range.startContainer);
    return [...range.getClientRects()].some(
      (box) => x >= box.left && x <= box.right && y >= box.top && y <= box.bottom,
    );
  };
  let cursor = "";
  window.addEventListener(
    "mousemove",
    ({ target, clientX: x, clientY: y }) => {
      if (!(target instanceof Element)) return;
      let next = getComputedStyle(target).cursor;
      if (next === "auto") next = typing(target) || overText(x, y) ? "text" : "default";
      if (next === cursor) return;
      cursor = next;
      tell({ type: "cursor", cursor, x, y });
    },
    { capture: true, passive: true },
  );
  // Coming back, say it again: the canvas may have shown another since.
  root.addEventListener("mouseleave", () => (cursor = ""));

  /** What inside the page a scroll from here moves, if anything. */
  const scroller = (from, down) => {
    for (let at = from; at instanceof Element && at !== root; at = at.parentElement) {
      const room = at.scrollHeight - at.clientHeight;
      if (room < 1 || !/auto|scroll/.test(getComputedStyle(at).overflowY)) continue;
      if (down > 0 ? at.scrollTop < room - 1 : at.scrollTop > 0) return at;
    }
    return null;
  };
  window.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey || event.metaKey) {
        event.preventDefault();
        // A zoom is the canvas's in every tool, Navigate too: not the page's,
        // and not the whole window's (a pinch). The canvas zooms around here.
        const { clientX: x, clientY: y, deltaY, deltaMode, ctrlKey, metaKey } = event;
        tell({ type: "wheel-zoom", x, y, deltaY, deltaMode, ctrlKey, metaKey });
      } else if (full && !scroller(event.target, event.deltaY)) {
        // A full page has nowhere to scroll, so the canvas moves instead.
        event.preventDefault();
        tell({ type: "pan", x: event.deltaX, y: event.deltaY });
      } else if (using) {
        tell({ type: "scrolled" });
        // With Shift, a mouse's wheel says it scrolls sideways.
        if (!event.shiftKey || event.deltaY) return;
        event.preventDefault();
        const unit = event.deltaMode === 1 ? 16 : 1;
        const at = scroller(event.target, event.deltaX) ?? window;
        at.scrollBy({ top: event.deltaX * unit, behavior: "instant" });
      }
    },
    { passive: false },
  );

  // The desktop app's web view reports a trackpad pinch as gestures, not a
  // wheel. Over the page they're the canvas's zoom too.
  for (const type of ["gesturestart", "gesturechange"]) {
    window.addEventListener(
      type,
      (event) => {
        event.preventDefault();
        const phase = type === "gesturestart" ? "start" : "change";
        tell({ type: "pinch", phase, scale: event.scale, x: event.clientX, y: event.clientY });
      },
      { passive: false },
    );
  }

  // Inspect: the canvas says where the mouse is, and this says which element
  // is there. It keeps saying where the two are as the page scrolls or changes.
  const marks = { over: null, selected: null };
  const said = { over: "", selected: "" };
  const elementAt = (x, y) => {
    let found = document.elementFromPoint(x, y);
    while (found?.shadowRoot) {
      const inner = found.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === found) break;
      found = inner;
    }
    return found === root ? null : found;
  };

  // The layers: the page's elements as rows, with only what's been opened.
  const ROW = 5000; // more than this many at once helps nobody
  const LEFT_OUT = new Set(["script", "style", "link", "meta", "template", "noscript"]);
  const KINDS = [
    ["image", "img, picture, svg, video, canvas"],
    ["shape", "svg *"],
    ["link", "a"],
    ["button", "button, summary, [role=button]"],
    ["field", "input, textarea, select"],
    ["list", "ul, ol, dl, menu"],
    ["embed", "iframe, object, embed"],
  ];
  const ids = new WeakMap();
  const elements = new Map(); // by id, for the rows last sent
  let lastId = 0;
  const idOf = (element) => {
    if (!ids.has(element)) ids.set(element, ++lastId);
    return ids.get(element);
  };
  const around = (element) => element.parentElement ?? element.getRootNode().host ?? null;
  const inside = (element) =>
    [...(element.shadowRoot?.children ?? []), ...element.children].filter(
      (child) => !LEFT_OUT.has(child.localName),
    );
  const wordsIn = (element) => {
    let words = "";
    for (const node of element.childNodes)
      if (node.nodeType === Node.TEXT_NODE) words += node.data.slice(0, 200);
    return words.replace(/\s+/g, " ").trim().slice(0, 80);
  };
  // A component the page marks as where its layers start is an instance of it.
  const kindOf = (element) =>
    (element.matches("[data-mergetray-layers]") ? "component" : null) ??
    KINDS.find(([, tags]) => element.matches(tags))?.[0] ??
    (element.localName.includes("-") ? "component" : wordsIn(element) ? "text" : "frame");
  const labelOf = (element) =>
    (
      wordsIn(element) ||
      element.getAttribute("aria-label") ||
      element.getAttribute("alt") ||
      element.getAttribute("placeholder") ||
      (element.id && `#${element.id}`) ||
      (element.classList[0] && `.${element.classList[0]}`) ||
      ""
    ).slice(0, 80);
  let opened = new WeakSet();
  let saidTree = "null";
  // The row that stands for an element: its own, or the closed one it's in.
  const rowOf = (element) => {
    for (let at = element; at; at = around(at))
      if (elements.get(ids.get(at)) === at) return ids.get(at);
    return null;
  };
  let redraw = 0;
  const tellTreeSoon = () => {
    if (!marks.selected || redraw) return;
    redraw = setTimeout(() => {
      redraw = 0;
      tellTree();
    }, 150);
  };
  const changes = new MutationObserver(tellTreeSoon);
  const watched = new WeakSet();
  const watchTree = (node) => {
    if (watched.has(node)) return;
    watched.add(node);
    changes.observe(node, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ["id", "class", "style", "hidden"],
    });
  };
  const tellTree = () => {
    let rows = null;
    elements.clear();
    if (marks.selected && document.body) {
      rows = [];
      watchTree(root);
      const { own, within } = changedElements();
      const add = (element, depth, parent) => {
        if (rows.length >= ROW) return;
        const id = idOf(element);
        elements.set(id, element);
        if (element.shadowRoot) watchTree(element.shadowRoot);
        const children = inside(element);
        const open = children.length > 0 && opened.has(element);
        const name = element.localName;
        const kind = kindOf(element);
        const label = labelOf(element);
        const hidden = element.hasAttribute(VIEWS.hidden);
        const locked = element.hasAttribute(VIEWS.locked);
        const unseen = hidden || element.checkVisibility?.() === false;
        // It has a change itself, or something inside it does.
        const edit = own.has(element) ? "own" : within.has(element) ? "within" : null;
        rows.push({ id, parent, depth, kind, name, label, kids: children.length > 0, open, unseen, hidden, locked, edit });
        if (open) for (const child of children) add(child, depth + 1, id);
      };
      // A page can say where its layers start, as a component on its own
      // does: the rest is only what holds it.
      add(document.querySelector("[data-mergetray-layers]") ?? document.body, 0, 0);
    }
    const now = JSON.stringify(rows);
    if (now === saidTree) return;
    saidTree = now;
    tell({ type: "tree", rows });
  };
  const select = (element) => {
    marks.selected = element;
    if (element) {
      opened.add(document.body);
      for (let at = around(element); at; at = around(at)) opened.add(at);
    }
    tellTree();
    tellProperties();
  };
  // Scrolls the page only when the element is out of sight in it.
  const bringIn = (element) => {
    const { top, bottom, height } = element.getBoundingClientRect();
    const tall = root.clientHeight;
    if (height > 0 && (bottom < 1 || top > tall - 1 || (height < tall && (top < 0 || bottom > tall))))
      element.scrollIntoView({ block: height < tall ? "center" : "start", inline: "nearest", behavior: "instant" });
  };

  // How far what's inside an element sticks out of it, on each side. A box with
  // a fixed size doesn't grow with its contents.
  const spillOf = (element) => {
    const style = getComputedStyle(element);
    if (style.overflowX !== "visible" || style.display === "inline" || style.display === "contents") return null;
    const box = element.getBoundingClientRect();
    const out = { top: 0, right: 0, bottom: 0, left: 0 };
    for (const child of [...element.children].slice(0, 100)) {
      const { position } = getComputedStyle(child);
      if (position === "absolute" || position === "fixed") continue; // put there on purpose
      const inner = child.getBoundingClientRect();
      if (!inner.width || !inner.height) continue;
      out.top = Math.max(out.top, box.top - inner.top);
      out.left = Math.max(out.left, box.left - inner.left);
      out.right = Math.max(out.right, inner.right - box.right);
      out.bottom = Math.max(out.bottom, inner.bottom - box.bottom);
    }
    return Math.max(...Object.values(out)) > 1 ? out : null;
  };

  /** An element's margin, border and padding as they're drawn: top, right, bottom, left. */
  const spaceOf = (element, box) => {
    const style = getComputedStyle(element);
    // A scaled element's space is scaled with it.
    const wide = element.offsetWidth ? box.width / element.offsetWidth : 1;
    const tall = element.offsetHeight ? box.height / element.offsetHeight : 1;
    const inline = style.display === "inline" && !element.matches("img, svg, video, canvas, iframe, input, textarea, select, button");
    const sides = (name, end = "") =>
      ["top", "right", "bottom", "left"].map((side, n) => {
        // Words in a line have no margin above or below.
        if (name === "margin" && inline && n % 2 === 0) return 0;
        return (Number.parseFloat(style.getPropertyValue(`${name}-${side}${end}`)) || 0) * (n % 2 ? wide : tall);
      });
    return { margin: sides("margin"), border: sides("border", "-width"), padding: sides("padding") };
  };

  // The property inspector: what the selected element looks like, and changes
  // to it. They're on this page only, over whatever its stylesheets say, and
  // each keeps what was there before so it can be put back.
  let wanted = { props: [], every: false };
  let saidProperties = "null";
  let readAt = 0;
  const changed = new Map(); // element -> Map of what changed -> what it was
  const TEXTLESS = "input, textarea, select, img, video, canvas, iframe, svg, svg *, br, hr";
  // Where a change belongs in the code: the rule that sets the value, or the
  // one most about this element. `plain` in page_styles.rs does the same.
  const plain = (prelude) =>
    prelude
      .replace(/\/\*[^]*?\*\//g, " ")
      .replace(/["']/g, "")
      .trim()
      .replace(/\s+/g, " ")
      .replace(/ ?([,>+~():[\]=<]) ?/g, "$1")
      .replace(/::/g, ":")
      .replace(/^& /, "");
  const sheetOf = ({ href, ownerNode }) => {
    if (ownerNode?.dataset?.viteDevId) return ownerNode.dataset.viteDevId;
    const url = href && new URL(href);
    if (!url || url.hostname !== location.hostname) return "";
    return decodeURI(url.pathname).replace(/^\/@fs\//, "/");
  };
  // Next.js puts many files in one stylesheet with a name of its own, and says
  // in a comment where each one starts. The browser drops comments, so read the
  // stylesheet's text: how many rules does each file have in it?
  const bundles = new Map(); // a stylesheet's path -> { href, files: [{ name, end }], count }
  const FILE_START = /^\/\* \[([\w-]+)\]\/(.+?) \[[\w-]+\] \(css[^)]*\) \*\/$/gm;
  const unbundle = async (href, path) => {
    const known = bundles.get(path);
    if (known?.href === href) return;
    // Until the new one is read, a stylesheet with as many rules is laid out the same.
    bundles.set(path, { files: [], count: 0, ...known, href });
    try {
      const text = await (await fetch(href)).text();
      const starts = [...text.matchAll(FILE_START)];
      const files = [];
      let count = 0;
      starts.forEach((start, n) => {
        const part = new CSSStyleSheet();
        part.replaceSync(text.slice(start.index, starts[n + 1]?.index));
        count += part.cssRules.length;
        // A file that isn't the project's keeps where it's from, so it's never taken for one that is.
        files.push({ name: start[1] === "project" ? `/${start[2]}` : `[${start[1]}]/${start[2]}`, end: count });
      });
      if (bundles.get(path)?.href !== href) return;
      bundles.set(path, { href, files, count });
      if (files.length && marks.selected) tellProperties();
    } catch {
      // It can't be read; the stylesheet's own name is all there is.
    }
  };
  /** The file each of a stylesheet's own rules comes from, by its place in it. */
  const filesOf = (sheet) => {
    const name = sheetOf(sheet);
    if (!name || !sheet.href) return () => name;
    void unbundle(sheet.href, name);
    const { files, count } = bundles.get(name);
    if (!files.length || count !== sheet.cssRules.length) return () => name;
    return (at) => files.find(({ end }) => at < end)?.name ?? name;
  };
  window.addEventListener("load", () => {
    for (const sheet of document.styleSheets) {
      try {
        filesOf(sheet);
      } catch {
        // From another site.
      }
    }
  });
  const rulesOf = (sheet, found, media = true) => {
    const seen = new Map();
    const fileAt = filesOf(sheet);
    let name = "";
    const walk = (rules, path, scope, active, layered) => {
      for (const [at, rule] of [...rules].entries()) {
        if (rules === sheet.cssRules) name = fileAt(at);
        if (rule.styleSheet) {
          // An @import.
          try {
            rulesOf(rule.styleSheet, found, active && matchMedia(rule.media.mediaText).matches);
          } catch {
            // From another site.
          }
        } else if (rule.selectorText !== undefined && rule.style) {
          const here = [...path, rule.selectorText];
          const key = JSON.stringify([name, ...here.map(plain)]);
          const index = seen.get(key) ?? 0;
          seen.set(key, index + 1);
          const selector = !scope
            ? rule.selectorText
            : rule.selectorText.includes("&")
              ? rule.selectorText.replaceAll("&", `:is(${scope})`)
              : `:is(${scope}) :is(${rule.selectorText})`;
          found.push({ active, rule, selector, layered, order: found.length, place: { sheet: name, path: here, index } });
          if (rule.cssRules?.length) walk(rule.cssRules, here, selector, active, layered);
        } else if (rule.cssRules && !/^@(-webkit-)?keyframes/.test(rule.cssText)) {
          const text = rule.cssText;
          const applies = rule.media
            ? matchMedia(rule.media.mediaText).matches
            : !text.startsWith("@supports") || CSS.supports(rule.conditionText);
          walk(
            rule.cssRules,
            [...path, text.slice(0, text.indexOf("{")).trim()],
            scope,
            active && applies,
            layered || text.startsWith("@layer"),
          );
        }
      }
    };
    walk(sheet.cssRules, [], "", media, false);
  };
  const parts = (selector) => selector.match(/(?:\([^()]*(?:\([^()]*(?:\([^()]*\)[^()]*)*\)[^()]*)*\)|[^,(])+/g) ?? [];
  const many = (text, what) => text.match(what)?.length ?? 0;
  const weight = (selector) => {
    const bare = selector.replace(/:where\([^)]*\)/g, "").replace(/:(is|not|has)\(/g, " ");
    const names = bare.replace(/\[[^\]]*\]/g, ".a");
    return (
      many(names, /#[\w-]/g) * 1e6 +
      many(names, /\.[\w-]|(?<!:):(?!:)[\w-]/g) * 1e3 +
      many(names, /(?<![\w\\.#:-])[a-z][\w-]*/gi)
    );
  };
  const everyRule = () => {
    const found = [];
    for (const sheet of document.styleSheets) {
      try {
        if (!sheet.disabled) rulesOf(sheet, found);
      } catch {
        // From another site, which doesn't let pages read it.
      }
    }
    return found;
  };
  /** Each rule that styles `element` now, as it is, the strongest last. */
  const rulesFor = (element, every = false, found = everyRule()) => {
    const mine = [];
    for (const each of found) {
      if (!each.active && !every) continue;
      const matching = parts(each.selector).filter((part) => {
        try {
          return !/:(hover|focus|active|visited)/.test(part) && element.matches(part);
        } catch {
          return false;
        }
      });
      if (!matching.length) continue;
      const strongest = matching.sort((a, b) => weight(b) - weight(a))[0];
      const rank = (each.layered ? 0 : 1e10) + weight(strongest);
      const last = strongest.trim().split(/[\s>+~]+(?![^(]*\))/).at(-1);
      mine.push({ ...each, rank, own: /[.#[]/.test(last), scoped: /[.#[]/.test(strongest) });
    }
    return mine.sort((a, b) => a.rank - b.rank || a.order - b.order);
  };
  const reach = ({ selector }) => {
    try {
      return document.querySelectorAll(selector).length;
    } catch {
      return 1;
    }
  };
  const SIDES = [
    ["margin-top", "margin-right", "margin-bottom", "margin-left"],
    ["padding-top", "padding-right", "padding-bottom", "padding-left"],
    ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"],
  ];
  /** The sides or corners next to `name` that are 0 unless `best` sets them,
   * or, for a border, `border-image` when none is shown, since `border` takes it out. */
  const zeroOf = (name, best) => {
    const border = /^border-(top|right|bottom|left)-(width|style|color)$/.test(name);
    const sides = SIDES.find((each) => each.includes(name));
    if (!border && !sides) return [];
    const elements = [...document.querySelectorAll(best.selector)];
    if (elements.length > 12) return [];
    if (border) {
      const shown = (element) => getComputedStyle(element).getPropertyValue("border-image-source") !== "none";
      // A selector that matches nothing here, like `::before`, can't be checked.
      return elements.length && !elements.some(shown) ? ["border-image"] : [];
    }
    return elements.reduce((left, element) => {
      const style = getComputedStyle(element);
      const others = rulesFor(element, true).filter(({ rule }) => rule !== best.rule);
      const sets = (side) =>
        others.some(({ rule }) => [...rule.style].includes(side) && !/^0(px)?$/.test(rule.style.getPropertyValue(side)));
      return left.filter((side) => style.getPropertyValue(side) === "0px" && !sets(side));
    }, sides);
  };
  const homes = new WeakMap(); // element -> Map of property -> where it goes, for each set of rules it's had
  // The page's rules as they are for the edit being made, and the ones for each
  // element. A page can change its rules in place, and nothing says so, which is
  // why every edit looks again.
  let page = [];
  let matched = new WeakMap();
  /** Before an edit. One that goes on with the last one keeps the elements'
   * rules while the page's are the same: matching hundreds takes a while. */
  const lookAgain = (goesOn = false) => {
    const now = everyRule();
    const same = (one, n) =>
      one.rule === page[n].rule && one.selector === page[n].selector && one.active === page[n].active && one.layered === page[n].layered;
    if (!goesOn || now.length !== page.length || !now.every(same)) matched = new WeakMap();
    page = now;
  };
  const rulesNow = (element) => {
    if (!matched.has(element)) matched.set(element, rulesFor(element, false, page));
    return matched.get(element);
  };
  /** Where a change to `name` on `element` goes now. It stays the same, with
   * what the value was, for as long as the same rules apply and set it. A
   * change made here can be in the rule it goes to, so that one's not asked. */
  const homeOf = (element, name) => {
    const rules = rulesNow(element);
    // What the element's own style attribute had before any change here.
    const own = changed.get(element)?.has(name) ? changed.get(element).get(name)[0] : element.style.getPropertyValue(name);
    const madeBy = (home) => {
      const key = home.path && placeOf(home);
      return JSON.stringify([
        Boolean(own), innerWidth, innerHeight,
        rules.map(({ place, rule }) => [placeOf(place), placeOf(place) !== key && [...rule.style].includes(name)]),
      ]);
    };
    if (!homes.has(element)) homes.set(element, new Map());
    const known = homes.get(element);
    if (!known.has(name)) known.set(name, []);
    const before = known.get(name).find(({ home, by }) => by === madeBy(home));
    if (before) {
      // The page may have the same rule in a new stylesheet.
      const key = before.home.path && placeOf(before.home);
      const live = key && rules.find(({ place }) => placeOf(place) === key);
      if (live) ruleAt.set(before.home, live.rule);
      return before.home;
    }
    let home = { why: "no CSS rule is only about this element" };
    if (own) home = { why: "it's set in the element's own style attribute" };
    else {
      const setting = rules.filter(({ rule }) => [...rule.style].includes(name));
      const winner = setting.findLast(({ rule }) => rule.style.getPropertyPriority(name)) ?? setting.at(-1);
      // Not a rule for every paragraph because of one, unless it's the only
      // one. A rule such as `.tabs a` is fine while it's for a handful.
      const about = (each) => each.own || reach(each) <= (each.scoped ? 12 : 1);
      const strong = (each) => !winner || each.rank >= winner.rank;
      const best =
        winner && about(winner)
          ? winner
          : (rules.findLast((each) => about(each) && strong(each) && each.place.path.length === 1) ??
            rules.findLast((each) => about(each) && strong(each)));
      if (best)
        home = {
          ...best.place,
          others: reach(best) - 1,
          was: best.rule.style.getPropertyValue(name),
          set: [...best.rule.style].includes(name),
          shown: getComputedStyle(element).getPropertyValue(name),
          zero: zeroOf(name, best),
        };
      if (best) ruleAt.set(home, best.rule);
    }
    known.get(name).push({ home, by: madeBy(home) });
    return home;
  };
  const ruleAt = new WeakMap(); // where a change goes -> the page's own rule
  const taken = new WeakMap(); // element -> the rules values were taken out of, and the values
  // What's been written to rules, also before this page loaded.
  let edited = [];
  const editsOf = (element) => {
    if (!edited.length) return [];
    const places = new Set(rulesFor(element).map(({ place }) => JSON.stringify([place.sheet, place.path, place.index])));
    return edited.filter(({ key }) => places.has(key));
  };
  /** The properties something sets on an element, rather than its browser. */
  let setting = { element: null, at: 0, names: [], changed: [] };
  const setOn = (element) => {
    if (setting.element !== element || performance.now() - setting.at > 1000)
      setting = {
        element,
        at: performance.now(),
        names: [...new Set([...element.style, ...rulesFor(element).flatMap(({ rule }) => [...rule.style])])],
        changed: editsOf(element).flatMap(({ names }) => names),
      };
    return setting;
  };
  let writes = [];
  /** Answers a person's edit, also when there's nothing to write for it. */
  const tellWrites = (edit) => {
    tell({ type: "write", edit, writes });
    writes = [];
  };
  // Once the page has a change from its own stylesheet, show that instead.
  const settle = () => {
    for (const [element, before] of changed) {
      const { style } = element;
      const motion = [style.getPropertyValue("transition"), style.getPropertyPriority("transition")];
      const computed = getComputedStyle(element);
      let quiet = false;
      for (const [name, was] of before) {
        if (/^[@#]/.test(name) || name.startsWith("transition")) continue;
        const now = [style.getPropertyValue(name), style.getPropertyPriority(name)];
        if (!now[0] || now[1] !== "important" || !ruled(element, name)) continue;
        if (!quiet) style.setProperty("transition", "none", "important");
        quiet = true;
        const shown = computed.getPropertyValue(name);
        style.removeProperty(name);
        if (was[0]) style.setProperty(name, ...was);
        if (computed.getPropertyValue(name) !== shown) style.setProperty(name, ...now);
      }
      if (!quiet) continue;
      computed.getPropertyValue("opacity"); // take it in before motion is back
      if (motion[0]) style.setProperty("transition", ...motion);
      else style.removeProperty("transition");
      if (element.getAttribute("style") === "") element.removeAttribute("style");
    }
  };
  // Undo: what each value was asked to be before and after a change. A value in
  // a stylesheet is its rule's; anything else is the element's own.
  const LOAD = Math.random(); // ids mean nothing once the page has reloaded
  const asks = new Map(); // where the rule is -> its selector and its values
  const ownAsks = new Map(); // element -> its values
  const touched = new Map(); // id -> element
  const placeOf = ({ sheet, path, index }) => JSON.stringify([sheet, path, index]);
  const ruled = (element, name) => {
    const home = /^[@#]/.test(name) ? null : homeOf(element, name);
    return home?.path ? home : null;
  };
  /** What `name` was asked to be where `home` is, or on the element itself. */
  const askedAt = (element, name, home) =>
    (home ? asks.get(placeOf(home))?.values : ownAsks.get(element))?.get(name) ?? null;
  /** The selector a rule's elements match, nesting included. */
  const selectorAt = (place) => {
    const key = placeOf(place);
    const found = [];
    for (const sheet of document.styleSheets) {
      try {
        if (!sheet.disabled) rulesOf(sheet, found);
      } catch {
        // From another site.
      }
    }
    return found.find((each) => placeOf(each.place) === key)?.selector ?? null;
  };
  const valuesOf = (rule) => {
    const key = placeOf(rule);
    if (!asks.has(key)) asks.set(key, { selector: selectorAt(rule) ?? rule.path.at(-1), values: new Map() });
    return asks.get(key).values;
  };
  /** Elements with a change on them, and everything those are in. */
  const changedElements = () => {
    const own = new Set();
    const within = new Set();
    const some = (values) => [...values.values()].some((value) => value !== null);
    for (const [element, values] of ownAsks) {
      if (!element.isConnected) ownAsks.delete(element);
      else if (some(values)) own.add(element);
    }
    for (const { selector, values } of asks.values()) {
      if (!some(values)) continue;
      try {
        for (const element of document.querySelectorAll(selector)) own.add(element);
      } catch {
        // A nested rule's selector means nothing by itself.
      }
    }
    for (const element of own)
      for (let at = around(element); at && !within.has(at); at = around(at)) within.add(at);
    return { own, within };
  };
  let step = null;
  /** Changes a value where `at` says, or where it goes now. */
  const change = (element, name, value, typed = false, at = undefined) => {
    const home = at === undefined ? ruled(element, name) : at;
    const names = step?.get(element) ?? new Map();
    step?.set(element, names);
    if (!names.has(name)) names.set(name, { before: askedAt(element, name, home), home });
    // Without a rule, it's the element's own, even if a rule would take it now.
    const fresh = home || /^[@#]/.test(name) ? null : homeOf(element, name);
    const own = fresh?.path ? { why: "it's set in the element's own style attribute" } : fresh;
    const now = makeChange(element, name, value, typed, home ?? own);
    if (home) valuesOf(home).set(name, now);
    else ownAsks.set(element, (ownAsks.get(element) ?? new Map()).set(name, now));
  };
  /** Makes changes that are undone together. */
  const inOneStep = (edit, make) => {
    step = new Map();
    make();
    const changes = [...step].flatMap(([element, names]) => {
      touched.set(idOf(element), element);
      return [...names].map(([name, { before, home }]) => ({
        load: LOAD,
        id: idOf(element),
        name,
        before,
        after: askedAt(element, name, home),
        home,
      }));
    });
    step = null;
    tellTreeSoon();
    const real = changes.filter(({ before, after }) => before !== after);
    if (real.length) tell({ type: "step", edit, changes: real });
  };
  /** Puts values back to what they were, or on again. */
  const replay = (changes) => {
    let shown = null;
    for (const { load, id, name, value, home } of changes) {
      let element = load === LOAD ? touched.get(id) : null;
      if (!element?.isConnected && home) {
        try {
          // The whole rule, not only its last selector: `#a .card` and `#b .card` are both `.card`.
          const selector = selectorAt(home);
          element = selector ? document.querySelector(selector) : null;
        } catch {
          element = null;
        }
      }
      if (element?.isConnected) {
        if (value === null) grown.get(element)?.delete(name);
        // Back where it was changed, even once the page's size picks another rule.
        const live = home && ruled(element, name);
        change(element, name, value, true, live && placeOf(live) === placeOf(home) ? live : home);
        shown ??= element;
      } else if (home) writes.push({ name, value, home: { ...home, others: 0 } }); // on another page
    }
    if (shown && marks.selected && shown !== marks.selected) {
      select(shown);
      bringIn(shown);
    }
  };
  /** Makes the change, and says what the value is now asked to be. */
  const makeChange = (element, name, value, typed, at = undefined) => {
    const before = changed.get(element) ?? new Map();
    changed.set(element, before);
    setting.element = null;
    const home = /^[@#]/.test(name) ? null : at === undefined ? homeOf(element, name) : at;
    const clear = value === "" && home;
    if (clear) {
      const { path, set } = home;
      // Not set where changes go, so there's only the change to put back.
      if (path && !set) value = null;
    }
    const back = value === null;
    if (back) {
      for (const { names, home } of editsOf(element)) {
        if (!names.includes(name)) continue;
        // Undo is for one rule. Another, such as another size's, keeps its edit.
        if (!step && !(at?.path && placeOf(at) === placeOf(home))) continue;
        names.splice(names.indexOf(name), 1);
        writes.push({ name, value: null, home });
      }
      if (!before.has(name)) {
        if (!before.size) changed.delete(element);
        // Nothing left to undo here, but another rule, such as another theme's, can still have it.
        if (at?.path) writes.push({ name, value: null, home: at });
        return null;
      }
    }
    let now = value;
    if (/^[@#]/.test(name)) writes.push({ name, value, home: { why: "only styles are written to code" } });
    if (name === "#text") {
      if (!before.has(name)) before.set(name, element.textContent);
      const words = back ? before.get(name) : value;
      // Keep the page's own text node when it has one: its framework may hold on to it.
      if (element.childNodes.length === 1 && element.firstChild.nodeType === Node.TEXT_NODE)
        element.firstChild.nodeValue = words;
      else element.textContent = words;
    } else if (name.startsWith("@")) {
      const attribute = name.slice(1);
      if (!before.has(name)) before.set(name, element.getAttribute(attribute));
      const next = back ? before.get(name) : value;
      if (next === null || (next === "" && !back && (attribute === "id" || attribute === "class")))
        element.removeAttribute(attribute);
      else element.setAttribute(attribute, next);
      matched = new WeakMap(); // other rules can apply to anything in it
    } else {
      const { style } = element;
      if (!before.has(name)) before.set(name, [style.getPropertyValue(name), style.getPropertyPriority(name)]);
      // Picked what it is without being set: nothing to write. A typed 0 is one.
      if (!typed && home.set === false && value === home.shown) now = null;
      writes.push({ name, value: now, home });
      const rule = ruleAt.get(home);
      const out = taken.get(element) ?? new Map();
      taken.set(element, out);
      if (clear) {
        style.removeProperty(name);
        if (rule && !out.has(name)) out.set(name, [rule, rule.style.getPropertyValue(name), rule.style.getPropertyPriority(name)]);
        rule?.style.removeProperty(name);
      } else if (out.has(name)) {
        // Back into the rule it came out of, whichever applies now.
        const [from, ...was] = out.get(name);
        if (back) from.style.setProperty(name, ...was);
        out.delete(name);
      }
      if (clear) {
        // Gone from the rule, which is all there is to show.
      } else if (!back) style.setProperty(name, value, "important");
      else {
        if (before.get(name)[0]) style.setProperty(name, ...before.get(name));
        else style.removeProperty(name);
        // The page may have the change from its stylesheet by now. Don't wait
        // for the file to show what it was.
        const current = home.path && rulesFor(element).find(({ place }) => placeOf(place) === placeOf(home))?.rule;
        if (current && !home.set) current.style.removeProperty(name);
        else if (current && home.was !== undefined && current.style.getPropertyValue(name) !== home.was)
          current.style.setProperty(name, home.was, current.style.getPropertyPriority(name));
      }
    }
    if (back) before.delete(name);
    if (back && element.getAttribute("style") === "") element.removeAttribute("style");
    if (!before.size) changed.delete(element);
    return now;
  };
  // A box with a fixed size grows when a layout change makes its contents stick
  // out, and goes back when they fit again. A size the person set stays.
  const LAYOUT = /^(display|flex-direction|flex-wrap|justify-|align-(items|content)|(row-|column-)?gap|grid-|padding)/;
  const GROWS = [
    ["height", "auto", (spill) => (spill ? spill.top + spill.bottom : 0)],
    ["width", "fit-content", (spill) => (spill ? spill.left + spill.right : 0)],
  ];
  const grown = new WeakMap(); // element -> the sizes that grew by themselves
  const restyle = (element, changes, typed) => {
    const names = Object.keys(changes);
    const sizes = grown.get(element) ?? new Set();
    grown.set(element, sizes);
    for (const name of names) sizes.delete(name);
    const before = spillOf(element);
    const grew = new Set(sizes);
    const layout = names.some((name) => LAYOUT.test(name));
    const held = new Map();
    if (layout)
      for (const name of grew) {
        change(element, name, null);
        // The page's stylesheet may have the grown size by now. Measure with
        // the one it had.
        held.set(name, [element.style.getPropertyValue(name), element.style.getPropertyPriority(name)]);
        element.style.setProperty(name, homeOf(element, name).was || "auto", "important");
      }
    sizes.clear();
    if (!layout) for (const name of grew) sizes.add(name);
    for (const name of names) change(element, name, changes[name], typed);
    if (!layout) return;
    for (const [name, fits, amount] of GROWS) {
      const out = amount(spillOf(element));
      if (held.has(name)) {
        element.style.removeProperty(name);
        if (held.get(name)[0]) element.style.setProperty(name, ...held.get(name));
      }
      // What stuck out before this change was the page's own doing.
      if (out <= 1 || (!grew.has(name) && amount(before) > 1)) continue;
      if (name in changes || changed.get(element)?.has(name)) continue;
      change(element, name, fits);
      if (amount(spillOf(element)) < out) sizes.add(name);
      else change(element, name, null);
    }
  };
  const COLORS = ["color", "background-color", "border-top-color", "fill", "stroke"];
  /** The colors an element shows, as [property, color]. */
  const colorsOf = (element) => {
    const style = getComputedStyle(element);
    const drawn = element instanceof SVGElement;
    return COLORS.filter((name) =>
      name === "color"
        ? !drawn && wordsIn(element)
        : name === "border-top-color"
          ? Number.parseFloat(style.borderTopWidth) > 0
          : name === "background-color" || (drawn && element.localName !== "svg" && element.localName !== "g"),
    )
      .map((name) => [name, style.getPropertyValue(name)])
      .filter(([, color]) => /^(?!rgba\(0, 0, 0, 0\)|none|transparent|url|context)/.test(color));
  };
  const family = (element) => [element, ...[...element.querySelectorAll("*")].slice(0, 250)];
  let recoloring = { turn: 0, uses: [] };
  const fonts = () => {
    const found = new Set([getComputedStyle(document.body).fontFamily]);
    for (const font of document.fonts) found.add(font.family);
    for (const font of ["system-ui", "Georgia, serif", "Helvetica Neue, sans-serif", "ui-monospace, monospace"]) found.add(font);
    return [...found].slice(0, 40);
  };
  function tellProperties() {
    readAt = performance.now();
    const element = marks.selected;
    let properties = null;
    if (element) {
      const style = getComputedStyle(element);
      const read = (names) => Object.fromEntries(names.map((name) => [name, style.getPropertyValue(name)]));
      const typed = element.computedStyleMap?.();
      const parent = around(element);
      const colors = new Map();
      for (const each of family(element))
        for (const [, color] of colorsOf(each)) colors.set(color, (colors.get(color) ?? 0) + 1);
      const box = element.getBoundingClientRect();
      const words = element.childElementCount || element.matches(TEXTLESS) ? null : element.textContent;
      properties = {
        id: idOf(element),
        tag: element.localName,
        label: labelOf(element),
        svg: element instanceof SVGElement,
        // Words on their own, rather than a box or a control with words in it.
        words: ["text", "link"].includes(kindOf(element)) && wordsIn(element) !== "",
        parent: parent ? getComputedStyle(parent).display : "",
        text: words !== null && words.length < 5000 ? words : null,
        attributes: Object.fromEntries([...element.attributes].map(({ name, value }) => [name, value.slice(0, 2000)])),
        css: read(wanted.props),
        every: wanted.every ? read([...style].filter((name) => !name.startsWith("-")).sort()) : null,
        auto: ["width", "height", "top", "right", "bottom", "left"].filter((name) => String(typed?.get(name)) === "auto"),
        sized: { width: String(typed?.get("width")), height: String(typed?.get("height")) },
        size: { width: element.offsetWidth ?? box.width, height: element.offsetHeight ?? box.height },
        spill: spillOf(element),
        changed: [...new Set([...(changed.get(element)?.keys() ?? []), ...setOn(element).changed])],
        set: setOn(element).names,
        colors: [...colors].sort(([, a], [, b]) => b - a).slice(0, 24).map(([color, count]) => ({ color, count })),
        fonts: fonts(),
      };
    }
    const now = JSON.stringify(properties);
    if (now === saidProperties) return;
    saidProperties = now;
    tell({ type: "properties", properties });
  }
  // The element a change is for. It may no longer be the selected one.
  const meant = (id) => (marks.selected && idOf(marks.selected) === id ? marks.selected : elements.get(id));

  let following = false;
  const follow = () => {
    for (const mark of ["over", "selected"]) {
      if (marks[mark] && !marks[mark].isConnected) {
        marks[mark] = null;
        if (mark === "selected") select(null);
      }
      const element = marks[mark];
      let box = null;
      if (element) {
        const { x, y, width, height } = element.getBoundingClientRect();
        box = { x, y, width, height, name: element.localName, id: idOf(element), row: rowOf(element) };
        if (mark === "selected") {
          box.spill = spillOf(element);
          box.space = spaceOf(element, box);
        }
      }
      const now = JSON.stringify(box);
      if (now === said[mark]) continue;
      said[mark] = now;
      tell({ type: "mark", mark, box });
    }
    // Styles change on their own too: a hover, an animation, a new size.
    if (marks.selected && performance.now() - readAt > 250) tellProperties();
    following = Boolean(marks.over || marks.selected);
    if (following) requestAnimationFrame(follow);
  };

  window.addEventListener("message", ({ isTrusted, source, origin, data }) => {
    // The page's own scripts can make up a message that says it's from the
    // canvas, but not one the browser sent.
    if (!isTrusted || source !== parent || origin !== canvas || data?.canvas !== true) return;
    if (data.type === "full") setFull(data.height);
    else if (data.type === "using") using = data.on;
    else if (data.type === "click") {
      const target = elementAt(data.at.x, data.at.y);
      target?.closest("a[href], button, input, select, textarea, [tabindex], [contenteditable]")?.focus();
      target?.dispatchEvent(
        new MouseEvent("click", {
          bubbles: true, cancelable: true, composed: true, view: window,
          detail: 1, clientX: data.at.x, clientY: data.at.y,
        }),
      );
    }
    else if (data.type === "scroll") {
      // Inspect lies over the page, so its scrolling comes by way of the canvas.
      const at = scroller(elementAt(data.at.x, data.at.y), data.y) ?? window;
      at.scrollBy({ left: data.x, top: data.y, behavior: "instant" });
    }
    else if (data.type === "inspect" && data.mark in marks) {
      const element = data.at
        ? elementAt(data.at.x, data.at.y)
        : data.selector
          ? document.querySelector(data.selector)
          : (data.id && elements.get(data.id)) || null;
      if (data.mark === "selected") {
        select(element);
        if (element && (data.id || data.selector)) bringIn(element);
      } else marks.over = element;
      if (!following) follow();
    } else if (data.type === "view" && elements.has(data.id) && data.view in VIEWS) {
      setView(elements.get(data.id), data.view, data.on === true);
      tellTree();
    } else if (data.type === "toggle" && elements.has(data.id)) {
      const element = elements.get(data.id);
      // With Option, everything inside it too.
      const each = data.all ? [element, ...element.querySelectorAll("*")] : [element];
      for (const one of each) {
        if (data.open) opened.add(one);
        else opened.delete(one);
      }
      tellTree();
    } else if (data.type === "scheme") {
      // A component in dark mode or light, the way Tailwind and shadcn switch:
      // a class on the root. That's the page's own attribute, so it changes
      // only once the page has loaded and hydrated.
      onRoot.scheme = data.dark === true ? "dark" : "light";
      styleRoot();
      const dark = data.dark === true;
      const turn = () => requestAnimationFrame(() => root.classList.toggle("dark", dark));
      if (document.readyState === "complete") turn();
      else window.addEventListener("load", turn, { once: true });
    } else if (data.type === "want") {
      wanted = { props: data.props, every: data.every };
      tellProperties();
    } else if (data.type === "style" && meant(data.id)) {
      lookAgain();
      inOneStep(data.edit, () => restyle(meant(data.id), data.changes, data.typed));
      tellWrites(data.edit);
      tellProperties();
    } else if (data.type === "undo" && meant(data.id)) {
      const element = meant(data.id);
      const names = new Set([...(changed.get(element)?.keys() ?? []), ...editsOf(element).flatMap(({ names }) => names)]);
      lookAgain();
      inOneStep(data.edit, () => {
        for (const name of names) change(element, name, null);
      });
      grown.delete(element);
      tellWrites(data.edit);
      tellProperties();
    } else if (data.type === "recolor" && meant(data.id)) {
      // One go at the picker sends many colors. They're all for the same uses.
      lookAgain(recoloring.turn === data.turn);
      if (recoloring.turn !== data.turn)
        recoloring = {
          turn: data.turn,
          uses: family(meant(data.id)).flatMap((each) =>
            colorsOf(each).filter(([, color]) => color === data.from).map(([name]) => [each, name]),
          ),
        };
      inOneStep(data.edit, () => {
        for (const [each, name] of recoloring.uses)
          for (const one of name === "border-top-color" ? ["top", "right", "bottom", "left"].map((side) => `border-${side}-color`) : [name])
            change(each, one, data.to);
      });
      tellWrites(data.edit);
      tellProperties();
    } else if (data.type === "bring") {
      if (marks.selected) bringIn(marks.selected);
    } else if (data.type === "replay") {
      lookAgain();
      replay(data.changes);
      tellTreeSoon();
      tellWrites(data.edit);
      tellProperties();
    } else if (data.type === "history") {
      // The page has the keyboard. Its own text comes first.
      if (typing(document.activeElement)) document.execCommand(data.way);
      else tell({ type: "history", way: data.way });
    } else if (data.type === "edited") {
      // Changes from before this page loaded.
      for (const { rule, names, values } of data.rules)
        names.forEach((name, n) => {
          const known = valuesOf(rule);
          if (!known.has(name)) known.set(name, values[n]);
        });
      tellTreeSoon();
      edited = data.rules.map(({ rule: { sheet, path, index }, names }) => ({
        key: JSON.stringify([sheet, path, index]),
        home: { sheet, path, index, others: 0, zero: [] },
        names,
      }));
      setting.element = null;
      tellProperties();
    } else if (data.type === "wrote") {
      // The dev server may take a moment to send the page its new styles.
      for (const wait of [250, 900, 2500]) setTimeout(settle, wait);
    } else if (data.type === "highlight") {
      tell({ type: "highlighted", count: highlight(data) });
    } else if (data.type === "collapse") {
      opened = new WeakSet();
      select(marks.selected);
    }
  });

  // Say where this page went, so the address bar and a reload keep up.
  // What the page is called, for the canvas's Screens. Apps often set it once
  // a screen has loaded, after its address changed, so the title is watched.
  let toldTitle = null;
  const tellTitle = () => {
    if (document.title === toldTitle) return;
    toldTitle = document.title;
    tell({ type: "title", url: location.href, title: toldTitle });
  };
  const watchTitle = () => {
    tellTitle();
    if (document.head) new MutationObserver(tellTitle).observe(document.head, { childList: true, subtree: true, characterData: true });
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", watchTitle, { once: true });
  else watchTitle();
  const here = () => {
    tell({ type: "location", url: location.href });
    // The new address has the page's title until the app changes it.
    toldTitle = null;
    tellTitle();
  };
  for (const name of ["pushState", "replaceState"]) {
    const original = history[name];
    history[name] = function (...args) {
      const result = original.apply(this, args);
      here();
      return result;
    };
  }
  for (const event of ["popstate", "hashchange", "pageshow"]) window.addEventListener(event, here);

  tell({ type: "ready" });
  here();
})();
