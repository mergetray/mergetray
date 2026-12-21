// Runs inside each variant's page. It picks the variant from the frame's name
// and keeps the frames at the same place. Outside the canvas it does nothing.
(() => {
  const PREFIX = "mergetray-variant:";
  if (window.parent === window || !window.name.startsWith(PREFIX)) return;
  document.documentElement.dataset.variant = window.name.slice(PREFIX.length);
  const tell = (message) => window.parent.postMessage({ canvas: true, ...message }, "*");

  const pathOf = (element) => {
    const path = [];
    for (let at = element; at.parentElement; at = at.parentElement)
      path.unshift([...at.parentElement.children].indexOf(at));
    return path;
  };
  const find = (path) =>
    path.reduce((at, index) => at?.children[index], document.documentElement) ?? null;

  // Takes differ in height, so "the same place" is a distance between two
  // sections, not a number of pixels.
  const marks = () => [
    0,
    ...[...document.querySelectorAll("section, article")].map(
      (element) => element.getBoundingClientRect().top + window.scrollY,
    ),
    document.documentElement.scrollHeight,
  ];
  const limit = () => document.documentElement.scrollHeight - window.innerHeight;

  const quiet = new Map(); // scroller -> ignore its events until
  const hush = (target) => quiet.set(target, performance.now() + 200);

  document.addEventListener(
    "scroll",
    ({ target }) => {
      if ((quiet.get(target) ?? 0) > performance.now()) return;
      if (target === document) {
        const y = window.scrollY;
        const at = marks();
        const index = Math.max(0, at.findLastIndex((top) => top <= y + 1));
        const span = (at[index + 1] ?? at[index]) - at[index];
        tell({
          type: "scroll",
          index,
          part: span > 0 ? (y - at[index]) / span : 0,
          end: y >= limit() - 1,
        });
      } else if (target instanceof Element) {
        const down = target.scrollHeight - target.clientHeight;
        const across = target.scrollWidth - target.clientWidth;
        tell({
          type: "scroll",
          path: pathOf(target),
          top: down > 0 ? target.scrollTop / down : 0,
          left: across > 0 ? target.scrollLeft / across : 0,
        });
      }
    },
    { capture: true, passive: true },
  );

  // Links off this server would leave the frame on a page it can't show.
  document.addEventListener(
    "click",
    (event) => {
      const link = event.target instanceof Element ? event.target.closest("a[href]") : null;
      if (link && (link.origin !== location.origin || link.pathname.startsWith("/docs")))
        event.preventDefault();
      if (event.isTrusted && event.target instanceof Element)
        tell({ type: "click", path: pathOf(event.target) });
    },
    true,
  );

  // Hold Z to zoom the canvas. While this page has the keyboard, pass it on.
  const typing = (element) =>
    element instanceof HTMLElement &&
    (element.isContentEditable || element.matches("input, textarea, select"));
  let holding = false;
  const zoomKey = (event) => {
    const down = event.type === "keydown";
    if (event.code === "KeyZ") {
      if (down && (event.metaKey || event.ctrlKey || typing(event.target))) return;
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
    // Let the page use Esc first, to close its own menus and dialogs.
    if (event.key === "Escape" && !event.defaultPrevented) tell({ type: "leave" });
  });
  // Full page: the frame grows to the page's height. Anything sized to the
  // window (100vh) would grow with it, so those sizes come from a variable
  // that full page pins to a normal screen's height.
  const root = document.documentElement;
  const screenHeight = window.innerHeight;
  let full = 0; // the screen height to pretend, or 0 while off
  root.style.setProperty("--canvas-vh", "1vh");
  const done = new WeakSet();
  const pinSizes = () => {
    for (const sheet of document.styleSheets) {
      if (done.has(sheet)) continue;
      try {
        [...sheet.cssRules].forEach((rule, index) => {
          if (rule instanceof CSSImportRule) return;
          const text = rule.cssText.replace(
            /(\d*\.?\d+)[sld]?vh\b/g,
            "calc($1 * var(--canvas-vh))",
          );
          if (text === rule.cssText) return;
          sheet.deleteRule(index);
          sheet.insertRule(text, index);
        });
        done.add(sheet);
      } catch {
        // Another site's stylesheet (fonts); it can't be read.
      }
    }
  };
  const realHeight = Object.getOwnPropertyDescriptor(window, "innerHeight");
  Object.defineProperty(window, "innerHeight", {
    configurable: true,
    get: () => full || (realHeight?.get?.call(window) ?? screenHeight),
  });
  const measure = () => {
    if (!full || !document.body) return;
    const height = document.body.getBoundingClientRect().bottom + window.scrollY;
    tell({ type: "height", height: Math.ceil(Math.max(full, height)) });
  };
  const setFull = (height) => {
    full = height;
    pinSizes();
    root.style.setProperty("--canvas-vh", full ? `${full / 100}px` : "1vh");
    window.dispatchEvent(new Event("resize"));
    measure();
  };
  window.addEventListener("load", () => {
    pinSizes();
    new ResizeObserver(measure).observe(document.body);
    measure();
  });

  const scrolls = (from, down) => {
    for (let at = from; at instanceof Element && at !== root; at = at.parentElement) {
      const room = at.scrollHeight - at.clientHeight;
      if (room < 1 || !/auto|scroll/.test(getComputedStyle(at).overflowY)) continue;
      if (down > 0 ? at.scrollTop < room - 1 : at.scrollTop > 0) return true;
    }
    return false;
  };
  window.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey) {
        event.preventDefault(); // a pinch would zoom the whole window
      } else if (full && !scrolls(event.target, event.deltaY)) {
        // A full page has nowhere to scroll, so the canvas moves instead.
        event.preventDefault();
        tell({ type: "pan", x: event.deltaX, y: event.deltaY });
      }
    },
    { passive: false },
  );

  window.addEventListener("message", ({ source, data }) => {
    if (source !== window.parent || data?.canvas !== true) return;
    if (data.type === "go") {
      // Replace, so the browser's Back button follows only the page in use.
      const to = new URL(data.route, location.origin);
      if (to.origin === location.origin && to.href !== location.href) location.replace(to.href);
    } else if (data.type === "full") {
      setFull(data.height);
    } else if (data.type === "scroll" && data.path) {
      const element = find(data.path);
      if (!element) return;
      hush(element);
      element.scrollTop = data.top * (element.scrollHeight - element.clientHeight);
      element.scrollLeft = data.left * (element.scrollWidth - element.clientWidth);
    } else if (data.type === "scroll") {
      const at = marks();
      const from = at[data.index] ?? 0;
      const top = data.end ? limit() : from + data.part * ((at[data.index + 1] ?? from) - from);
      hush(document);
      window.scrollTo({ top, behavior: "instant" });
    } else if (data.type === "click") {
      const element = find(data.path);
      if (!element) return;
      const options = { bubbles: true, cancelable: true, composed: true, button: 0 };
      for (const [Kind, type] of [
        [PointerEvent, "pointerdown"],
        [MouseEvent, "mousedown"],
        [PointerEvent, "pointerup"],
        [MouseEvent, "mouseup"],
        [MouseEvent, "click"],
      ])
        element.dispatchEvent(new Kind(type, options));
    }
  });

  // Say where this page went, so the other variants can go there too.
  const route = () => location.pathname + location.search + location.hash;
  const tellRoute = () => tell({ type: "route", route: route() });
  for (const name of ["pushState", "replaceState"]) {
    const original = history[name];
    history[name] = function (...args) {
      const before = location.pathname + location.search;
      const result = original.apply(this, args);
      // Pages rewrite the hash while scrolling; that isn't going anywhere.
      if (location.pathname + location.search !== before) tellRoute();
      return result;
    };
  }
  window.addEventListener("popstate", tellRoute);
  window.addEventListener("hashchange", tellRoute);
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) tellRoute(); // back to a page the browser kept
  });

  tell({ type: "ready" });
  tellRoute();
})();
