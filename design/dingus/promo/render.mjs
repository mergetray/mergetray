// Renders the film: node render.mjs              every frame, then the mp4
//                   node render.mjs sheet 0.5    a contact sheet with a still every 0.5 s
//
// First serve the pages, from apps/desktop: npx vite --config ../../design/dingus/promo/vite.config.mjs
// Then film the app: node film-app.mjs. The scripts need `playwright` where Node can find it, CH (a
// Chromium binary) and FFMPEG (an ffmpeg with x264). Clips and output go to /tmp/dingus-promo.
import { spawnSync } from "node:child_process";
import { mkdirSync, rmSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright";

const here = dirname(fileURLToPath(import.meta.url));
const [mode = "film", every = "0.5", from = "0", to = "999"] = process.argv.slice(2);
const FFMPEG = process.env.FFMPEG ?? "ffmpeg";
const WORKERS = 5;
const out = `/tmp/dingus-promo/${mode}`;
rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });

const browser = await chromium.launch({
  executablePath: process.env.CH,
  args: ["--use-angle=metal"],
});
const open = async () => {
  const page = await browser.newPage({ viewport: { width: 1080, height: 1080 } });
  page.on("pageerror", (error) => console.log("page error:", error.message));
  await page.goto(`http://localhost:5287/@fs${here}/film.html`);
  await page.waitForFunction(() => globalThis.film?.ready === true);
  return page;
};
const pages = await Promise.all(Array.from({ length: WORKERS }, open));
const { frames, scenes } = await pages[0].evaluate(() => ({ frames: film.frames, scenes: film.scenes }));
console.log(frames, JSON.stringify(scenes));
const step = mode === "sheet" ? Math.round(Number(every) * 60) : 1;
const wanted = [];
for (let i = Math.round(Number(from) * 60); i < Math.min(frames, Number(to) * 60); i += step) wanted.push(i);
let next = 0;
await Promise.all(
  pages.map(async (page) => {
    while (next < wanted.length) {
      const slot = next++;
      await page.evaluate((index) => film.draw(index), wanted[slot]);
      await page.screenshot({
        path: `${out}/${String(slot).padStart(5, "0")}.jpg`,
        type: "jpeg",
        quality: 97,
      });
    }
  }),
);
await browser.close();
const run = (args) => {
  const { status, stderr } = spawnSync(FFMPEG, ["-y", "-v", "error", ...args], { encoding: "utf8" });
  if (status !== 0) throw new Error(stderr);
};
if (mode === "sheet")
  run(["-i", `${out}/%05d.jpg`, "-vf", "scale=400:-1,tile=5x4:padding=6", "/tmp/dingus-promo/sheet-%d.jpg"]);
else
  run([
    "-framerate", "60", "-i", `${out}/%05d.jpg`,
    "-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p",
    "-c:v", "libx264", "-preset", "slow", "-crf", "15", "-profile:v", "high",
    "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv",
    "-movflags", "+faststart", "/tmp/dingus-promo/dingus.mp4",
  ]);
console.log("done", relative(process.cwd(), resolve(here)));
