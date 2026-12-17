// "How it works": six beats on a scroll spine. Each figure is the app itself,
// on its in-memory browser mock (built into /demo/), playing a short scene
// about the change that made this page.

/* ---------- 01 Streams, 02 The planning loop: the app itself ---------- */

// The app, on its in-memory browser mock (built into /demo/ by
// scripts/build-website.mjs). Visitors can click and scroll it. It's drawn at
// a desktop window's size, scaled to fit, and loaded only while the beat is
// close to the screen. The app follows the visitor's reduced-motion setting.
const APP_SIZE = { width: 1280, height: 800 };
// Narrower than this, the app is drawn too small to read, so it isn't loaded.
const MIN_APP_WIDTH = 560;
// How far ahead of the screen an app loads. Each one is a whole copy of the
// app, so only the beats near the screen have one running.
const LOAD_MARGIN = "300px 0px";

function mountAppDemo(
  figure,
  { url, title, lights, onVisible, startAtMiddle = false, replay = false },
) {
  // The app starts inert, so tabbing and screen readers pass over it (the text
  // below says what it shows). A pointer on the card turns it on; see
  // mountHowItWorks for how it goes back.
  figure.innerHTML = `
    <div class="app-window">
      <div class="app-view">
        <div class="app-stage">
          <iframe title="${title}" width="${APP_SIZE.width}" height="${APP_SIZE.height}" inert></iframe>
          ${lights ? '<span class="lights" aria-hidden="true"><i></i><i></i><i></i></span>' : ""}
        </div>
        <p class="app-fallback">Open this page on a wider screen to see the app at work.</p>
      </div>
      <p class="visually-hidden">Animated demo: ${title}.</p>
    </div>`;
  const appWindow = figure.querySelector(".app-window");
  const view = figure.querySelector(".app-view");
  const stage = figure.querySelector(".app-stage");
  const frame = figure.querySelector("iframe");
  // Any pointer movement or press on the card (not only entering it), so a
  // card that went inert on a Tab while the pointer rested on it comes back on.
  // While the app is on, the pointer's events go to the frame, not here.
  const turnOn = () => {
    if (frame.inert) frame.inert = false;
  };
  figure.addEventListener("pointermove", turnOn, { passive: true });
  figure.addEventListener("pointerdown", turnOn, { passive: true });
  // Hidden while it loads, then faded in once the app has drawn, so it never
  // shows a blank frame or pops in.
  const hide = () => {
    frame.classList.remove("is-shown");
  };
  let near = false;
  let loaded = false;
  frame.addEventListener("load", () => {
    // Unloading (about:blank) fires load too; only the app is shown.
    if (!loaded) return;
    setTimeout(() => {
      if (loaded) frame.classList.add("is-shown");
    }, 350);
  });
  const update = () => {
    const width = view.clientWidth;
    // Zoom, not a transform: inside a transformed frame the browser misplaces
    // drag and drop (the context doc's block handles), and zoom keeps it right.
    if (width > 0) stage.style.zoom = String(width / APP_SIZE.width);
    const wide = width >= MIN_APP_WIDTH;
    if (near && wide && !loaded) {
      loaded = true;
      frame.src = url;
    } else if (!near && replay && loaded) {
      // With replay, an app that scrolls well away is unloaded, so it stops
      // running, and loads afresh to play from the start when it comes back.
      loaded = false;
      hide();
      frame.src = "about:blank";
    }
    appWindow.classList.toggle("is-narrow", !loaded && !wide);
  };
  new ResizeObserver(update).observe(view);
  update();
  new IntersectionObserver(
    ([entry]) => {
      near = entry.isIntersecting;
      update();
    },
    // A little ahead of the screen, so it's ready by the time it scrolls in.
    { rootMargin: LOAD_MARGIN },
  ).observe(figure);
  if (!onVisible) return;
  // Tells the app once it's in view; the app acts on it once, when it's ready.
  let visible = false;
  const tell = () => {
    if (visible && loaded) onVisible(frame.contentWindow);
  };
  new IntersectionObserver(
    ([entry]) => {
      visible = entry.isIntersecting;
      tell();
    },
    // At the middle: once the card crosses the middle of the window.
    startAtMiddle ? { rootMargin: "-50% 0px -50% 0px" } : { threshold: 0.6 },
  ).observe(figure);
  frame.addEventListener("load", () => {
    setTimeout(tell, 2000);
  });
}

// 01: the app on Overview. In view, a pointer clicks the Homepage stream and it
// slides up: Sessions beside Context (`demo` in the mock).
function mountStreams(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo",
    title: "MergeTray, opening one stream from Overview",
    lights: false,
    replay: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

// 02: just the stream's Sessions and Context. When it reaches the middle of the
// window, a message goes into the session and the agent edits the plan
// (`demo=plan`).
function mountPlan(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo=plan",
    title: "MergeTray, planning in a session and its context doc",
    lights: false,
    replay: true,
    startAtMiddle: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

/* ---------- 03 Build ---------- */

// The stream's Code and Context in the app: in view, the files fill in as
// Claude Code writes them, and it ticks off the context doc's checklist
// (`demo=build`).
function mountBuild(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo=build",
    title: "MergeTray, an agent building from the plan and keeping it current",
    lights: false,
    replay: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

/* ---------- 04 The review loop ---------- */

// The stream's Sessions and Code in the app: in view, an Agent review session
// leaves comments on the real diff, and another session addresses them
// (`demo=review` in the mock).
function mountReview(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo=review",
    title: "MergeTray, an agent review and its comments being addressed",
    lights: false,
    replay: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

/* ---------- 05 The PR loop ---------- */

// The stream's Pull Request panel in the app: in view, the pull request opens
// as a draft, its checks run, a teammate's comment syncs in, the fix goes up,
// and it ends ready to merge (`demo=pr` in the mock).
function mountPullRequest(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo=pr",
    title: "MergeTray, a pull request from draft to ready to merge",
    lights: false,
    replay: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

/* ---------- 06 Workflows ---------- */

// The stream's Workflow panel in the app: in view, a Semi-automatic run goes
// round its steps, and starts over (`demo=workflow` in the mock).
function mountWorkflows(figure) {
  mountAppDemo(figure, {
    url: "/demo/?demo=workflow",
    title: "MergeTray, a Semi-automatic workflow running",
    lights: false,
    replay: true,
    onVisible: (app) => app?.postMessage("mergetray-demo:play", "*"),
  });
}

/* ---------- Spine ---------- */

function mountSpine(section) {
  const trace = section.querySelector("#trace");
  const spine = section.querySelector("#spine");
  const spineFill = section.querySelector("#spine-fill");
  const beats = [...section.querySelectorAll(".beat")];
  const pins = beats.map((beat) => beat.querySelector(".node-pin"));

  const update = () => {
    const tr = trace.getBoundingClientRect();
    if (tr.width === 0 || pins.length === 0) return;

    const pinYs = pins.map((pin) => {
      const pr = pin.getBoundingClientRect();
      return pr.top - tr.top + pr.height / 2;
    });
    const firstY = pinYs[0];
    const lastY = pinYs[pinYs.length - 1];
    const len = Math.max(1, lastY - firstY);

    spine.style.top = `${firstY}px`;
    spine.style.height = `${len}px`;

    const scrollY = window.scrollY;
    const vh = window.innerHeight;
    const maxScroll = Math.max(0, document.documentElement.scrollHeight - vh);
    const firstDoc = scrollY + tr.top + firstY;
    const lastDoc = scrollY + tr.top + lastY;

    const startScroll = Math.max(0, firstDoc - vh * 0.62);
    const endScroll = Math.min(lastDoc - vh * 0.45, maxScroll);

    let t = 0;
    if (maxScroll <= 2) {
      t = 1;
    } else if (endScroll <= startScroll + 1) {
      t = Math.max(0, Math.min(1, scrollY / maxScroll));
    } else {
      t = Math.max(0, Math.min(1, (scrollY - startScroll) / (endScroll - startScroll)));
    }

    const fillPx = t * len;
    spineFill.style.height = `${fillPx}px`;
    beats.forEach((beat, i) => {
      beat.classList.toggle("reached", i === 0 || fillPx >= pinYs[i] - firstY - 4);
    });
  };

  window.addEventListener("scroll", update, { passive: true });
  window.addEventListener("resize", update);
  if (typeof ResizeObserver !== "undefined") new ResizeObserver(update).observe(trace);
  document.fonts?.ready.then(update);
  requestAnimationFrame(update);
  return update;
}

const FIGURES = {
  streams: mountStreams,
  plan: mountPlan,
  build: mountBuild,
  review: mountReview,
  "pull-request": mountPullRequest,
  workflows: mountWorkflows,
};

/* ---------- Glow ---------- */

// Each card's border glows around the pointer when it's on or near the card,
// fading out over the last REACH pixels. Over an embedded app, the app reports
// where the pointer is.
const REACH = 120;

function mountGlow(section) {
  const cards = [...section.querySelectorAll(".how-figure")];
  // The warm glow behind the cards: one layer under all the beats.
  const trace = section.querySelector(".trace");
  const backdrop = document.createElement("div");
  backdrop.className = "how-glow";
  backdrop.setAttribute("aria-hidden", "true");
  trace?.prepend(backdrop);
  let x = -1e4;
  let y = -1e4;
  let frame = 0;
  const paint = () => {
    frame = 0;
    let nearest = 0;
    for (const card of cards) {
      const r = card.getBoundingClientRect();
      if (r.bottom < -REACH || r.top > window.innerHeight + REACH) continue;
      const dx = Math.max(r.left - x, 0, x - r.right);
      const dy = Math.max(r.top - y, 0, y - r.bottom);
      const near = Math.max(0, 1 - Math.hypot(dx, dy) / REACH);
      card.style.setProperty("--glow-x", `${Math.round(x - r.left)}px`);
      card.style.setProperty("--glow-y", `${Math.round(y - r.top)}px`);
      card.style.setProperty("--glow", (near * 0.85).toFixed(3));
      nearest = Math.max(nearest, near);
      // The window inside glows from the same point, in its own coordinates.
      const inner = card.querySelector(".app-window");
      if (inner) {
        const ir = inner.getBoundingClientRect();
        inner.style.setProperty("--glow-x", `${Math.round(x - ir.left)}px`);
        inner.style.setProperty("--glow-y", `${Math.round(y - ir.top)}px`);
      }
    }
    // The layer is fixed to the window, so the pointer's place is its own.
    backdrop.style.setProperty("--ambient-x", `${Math.round(x)}px`);
    backdrop.style.setProperty("--ambient-y", `${Math.round(y)}px`);
    const bar = section.querySelector(".how-intro")?.getBoundingClientRect();
    backdrop.style.setProperty("--ambient-top", `${Math.round(bar ? bar.bottom : 0)}px`);
    // ...and gone by the end of the beats, before the section below.
    const end = section.querySelector(".trace")?.getBoundingClientRect().bottom;
    backdrop.style.setProperty("--ambient-bottom", `${Math.round((end ?? window.innerHeight) + 80)}px`);
    backdrop.style.setProperty("--ambient-on", nearest.toFixed(3));
  };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(paint);
  };
  window.addEventListener(
    "pointermove",
    (event) => {
      if (event.pointerType === "touch") return;
      x = event.clientX;
      y = event.clientY;
      schedule();
    },
    { passive: true },
  );
  window.addEventListener("scroll", schedule, { passive: true });
  // Over an embedded app, the app reports the pointer, in its own pixels.
  window.addEventListener("message", (event) => {
    if (event.data?.type !== "mergetray-demo:pointer") return;
    const frameEl = [...section.querySelectorAll("iframe")].find(
      (candidate) => candidate.contentWindow === event.source,
    );
    if (!frameEl) return;
    const r = frameEl.getBoundingClientRect();
    const scale = r.width / frameEl.offsetWidth || 1;
    x = r.left + event.data.x * scale;
    y = r.top + event.data.y * scale;
    schedule();
  });
}

/* ---------- Tabs ---------- */

// The tabs beside the heading stick under the site header with it. The one
// for the beat being read is marked, and the line under it slides along.
function mountTabs(section) {
  const nav = section.querySelector(".how-tabs");
  if (!nav) return () => {};
  const line = nav.querySelector(".how-tabs-line");
  const tabs = [...nav.querySelectorAll("a")];
  const beats = tabs.map((tab) => section.querySelector(tab.getAttribute("href")));
  let current = -1;
  const mark = (index) => {
    const tab = tabs[index];
    if (!tab) return;
    tabs.forEach((other, i) => {
      if (i === index) other.setAttribute("aria-current", "true");
      else other.removeAttribute("aria-current");
    });
    line.style.width = `${tab.offsetWidth}px`;
    line.style.transform = `translateX(${tab.offsetLeft}px)`;
  };
  const update = () => {
    // A beat counts as reached once its top passes the middle of the window.
    const middle = window.innerHeight / 2;
    let index = 0;
    beats.forEach((beat, i) => {
      if (beat && beat.getBoundingClientRect().top < middle) index = i;
    });
    if (index !== current) {
      current = index;
      mark(index);
    }
  };
  const relayout = () => {
    mark(Math.max(0, current));
  };
  nav.addEventListener("click", (event) => {
    const tab = event.target.closest("a");
    const beat = tab && beats[tabs.indexOf(tab)];
    if (!beat) return;
    event.preventDefault();
    const smooth = !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    beat.scrollIntoView({ behavior: smooth ? "smooth" : "auto", block: "start" });
    history.replaceState(null, "", tab.getAttribute("href"));
  });
  window.addEventListener("scroll", update, { passive: true });
  window.addEventListener("resize", relayout);
  document.fonts?.ready.then(relayout);
  update();
  return update;
}

/* ---------- Color vision ---------- */

// A switch for red-green safe colors: the site's greens turn blue, and every
// embedded app switches to its own red-green safe mode. It's remembered.
const VISION_KEY = "mergetray.site.vision";

function mountVision(section) {
  const toggle = section.querySelector(".vision-switch");
  if (!toggle) return;
  const frames = () => [...section.querySelectorAll("iframe")];
  const current = () => (document.documentElement.dataset.vision === "red_green" ? "red_green" : "standard");
  const tell = (frame) =>
    frame.contentWindow?.postMessage({ type: "mergetray-demo:vision", value: current() }, "*");
  const apply = (value) => {
    document.documentElement.dataset.vision = value;
    toggle.setAttribute("aria-checked", String(value === "red_green"));
    for (const frame of frames()) tell(frame);
  };
  let saved = null;
  try {
    saved = localStorage.getItem(VISION_KEY);
  } catch {
    // Storage may be off; the switch still works for this visit.
  }
  apply(saved === "red_green" ? "red_green" : "standard");
  toggle.addEventListener("click", () => {
    const next = current() === "red_green" ? "standard" : "red_green";
    apply(next);
    try {
      localStorage.setItem(VISION_KEY, next);
    } catch {
      // Not remembered, but applied.
    }
  });
  // An app that loads (or reloads to replay) picks up the current setting.
  for (const frame of frames())
    frame.addEventListener("load", () => {
      setTimeout(() => tell(frame), 200);
    });
}

export function mountHowItWorks(section) {
  if (!section) return { update() {} };
  for (const figure of section.querySelectorAll("[data-figure]"))
    FIGURES[figure.dataset.figure]?.(figure);
  mountGlow(section);
  mountVision(section);
  // Tab in the page makes every app inert again, so keyboard users pass over
  // them. Tab inside an app (once a pointer has turned it on) stays in its frame.
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Tab") return;
    for (const frame of section.querySelectorAll(".app-stage iframe")) frame.inert = true;
  });
  // Cards fade up as they come into the window, and reset once they've left.
  section.classList.add("js-reveal");
  const reveal = new IntersectionObserver(
    (entries) => {
      for (const entry of entries)
        entry.target.classList.toggle("in-view", entry.isIntersecting);
    },
    { rootMargin: "0px 0px -8% 0px" },
  );
  for (const card of section.querySelectorAll(".how-figure")) reveal.observe(card);
  const updateTabs = mountTabs(section);
  const updateSpine = mountSpine(section);
  return {
    update() {
      updateSpine();
      updateTabs();
    },
  };
}
