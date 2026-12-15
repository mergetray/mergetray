import { Pen } from "../desktop/src/lib/explodedModule/pen";
import { mountExplodedModule } from "../desktop/src/lib/explodedModule/scene";
import { mountHowItWorks } from "./how-it-works";
import "./header";
import "./download";
import { STORY } from "./module";
import { startTyping } from "./typing";

startTyping(document.querySelector(".typed"));

// The drawing copies the page's colors. Safari can run this before the
// stylesheet applies, so wait for the page to load.
if (document.readyState !== "complete")
  await new Promise((resolve) => {
    window.addEventListener("load", resolve, { once: true });
  });

// The stylesheet follows the system theme. The drawing picks its colors again
// whenever data-theme changes.
const light = window.matchMedia("(prefers-color-scheme: light)");
const setTheme = () => {
  document.documentElement.dataset.theme = light.matches ? "light" : "dark";
};
setTheme();
light.addEventListener("change", setTheme);

// The switch is drawn like the module, in the same lettering.
const exploded = document.querySelector("#exploded");
const name = "EXPLODED VIEW";
const cap = 10;
const width = Pen.textWidth(name, cap);
const { segments } = new Pen().text(name, width / 2, 0, cap);
let letters = "";
for (let i = 0; i < segments.length; i += 4) {
  const [x1, y1, x2, y2] = segments.slice(i, i + 4);
  letters += `M${x1} ${-y1}L${x2} ${-y2}`;
}
const track = width + 14;
exploded.innerHTML = `<svg viewBox="-1 -11 ${track + 38} 22" width="${track + 38}" height="22" aria-hidden="true">
  <path d="${letters}" />
  <rect class="track" x="${track}" y="-9" width="36" height="18" rx="9" />
  <circle class="knob" cx="${track + 9}" cy="0" r="5" />
</svg>`;

// Framed tightly, so the module fills the height it's given.
const ROOM = { together: { w: 4.6, h: 3.7 }, apart: { w: 9.6, h: 9.6 } };

// The stylesheet sizes the module from the viewport's height. Together, it
// leaves room for everything above it and the harness strip below.
// Apart, it takes the whole height. Neither is taller than its width can fill.
const host = document.querySelector("#module");
const intro = document.querySelector(".intro");
const harnesses = document.querySelector(".harnesses");
const howSection = document.querySelector(".how-it-works");
const howIntro = howSection?.querySelector(".how-intro");
const howItWorks = mountHowItWorks(howSection);

const measure = () => {
  const box = host.getBoundingClientRect();
  const above = box.top + window.scrollY;
  const gap = parseFloat(getComputedStyle(host.closest("main")).rowGap) || 0;
  let peek = 110;
  if (harnesses) {
    peek = harnesses.getBoundingClientRect().height;
  } else if (howSection && howIntro) {
    const heading = howIntro.querySelector("h2") ?? howIntro;
    peek = heading.getBoundingClientRect().bottom - howSection.getBoundingClientRect().top;
  }
  // Leave a little room under the harness strip so it sits cleanly at the fold.
  const below = 28 + intro.getBoundingClientRect().bottom - box.bottom + gap + peek;
  const px = (n) => `${Math.round(n)}px`;
  host.style.setProperty("--above", px(above));
  host.style.setProperty("--below", px(below));
  host.style.setProperty(
    "--closed-cap",
    px((box.width * ROOM.together.h) / ROOM.together.w),
  );
  host.style.setProperty(
    "--open-cap",
    px((box.width * ROOM.apart.h) / ROOM.apart.w),
  );
  howItWorks.update();
};
measure();
window.addEventListener("resize", measure);
document.fonts?.ready.then(measure);
if (typeof ResizeObserver !== "undefined") {
  new ResizeObserver(() => howItWorks.update()).observe(host);
}

// Opening scrolls until the whole module is in the window, and no further than
// its top. Closing goes back to the top of the page, unless the reader has
// scrolled past the module. The scroll starts from where the page is and
// follows the parts, since the page is only tall enough once the module has
// grown. Scrolling by hand stops it.
let following = 0;
const stopFollowing = () => {
  cancelAnimationFrame(following);
  following = 0;
};
for (const type of ["wheel", "touchmove", "keydown"])
  window.addEventListener(type, stopFollowing, { passive: true });
// The open height, as the stylesheet resolves it.
const openHeight = () => {
  const probe = document.createElement("div");
  probe.style.cssText =
    "position:absolute;visibility:hidden;width:0;height:var(--open)";
  host.append(probe);
  const height = probe.getBoundingClientRect().height;
  probe.remove();
  return height;
};
const progressNow = () =>
  parseFloat(host.style.getPropertyValue("--exploded-progress")) || 0;
const scrollFor = (apart) => {
  stopFollowing();
  const box = host.getBoundingClientRect();
  const from = window.scrollY;
  let to = 0;
  if (apart) {
    const open = openHeight();
    to = Math.max(
      0,
      Math.min(
        box.top + from - 16,
        box.top + from + open + 16 - window.innerHeight,
      ),
    );
  } else if (box.bottom <= 0) {
    return;
  }
  if (to === from) return;
  const end = apart ? 1 : 0;
  const start = progressNow();
  const follow = () => {
    const progress = progressNow();
    const t =
      start === end
        ? 1
        : Math.min(1, Math.max(0, (progress - start) / (end - start)));
    window.scrollTo(0, from + (to - from) * t);
    following = t < 1 ? requestAnimationFrame(follow) : 0;
  };
  following = requestAnimationFrame(follow);
};

// Together, the module beckons with a faint shimmer every ten seconds.
let apart = false;
let handle = null;
const beckon = () => {
  if (!apart) handle?.shimmer();
};

try {
  handle = mountExplodedModule(host, STORY, {
    label: "MergeTray",
    fill: true,
    room: ROOM,
    // Framed this tightly, it only fits seen from about the side it starts on.
    tilt: { min: 0.95, max: 1.32 },
    zoom: false,
    apart: false,
    // Turn from the start, even before the page has focus.
    idleMotion: true,
    pauseOnBlur: false,
    hoverTogether: true,
    onToggle: (isApart) => {
      apart = isApart;
      exploded.setAttribute("aria-checked", String(apart));
      scrollFor(apart);
    },
  });
  exploded.addEventListener("click", handle.toggle);
  window.setTimeout(beckon, 2000);
  window.setInterval(beckon, 10000);
  exploded.hidden = false;
} catch (error) {
  console.warn("Could not draw the homepage model", error);
  host.hidden = true;
}
