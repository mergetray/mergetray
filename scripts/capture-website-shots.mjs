// Captures the still images the homepage's How it works shows on narrow
// screens, where the embedded app would be too small to use. Each scene is
// captured four times: dark and light, standard and red-green safe colors.
//
// It drives the app on its browser mock with Playwright, which isn't a
// dependency of this repository. To refresh the images:
//
//   pnpm dev:web                       # serves the mock, normally on :1420
//   npm install --prefix /tmp/mergetray-shots playwright
//   npx --prefix /tmp/mergetray-shots playwright install chromium
//   PLAYWRIGHT=/tmp/mergetray-shots/node_modules/playwright/index.mjs \
//     node scripts/capture-website-shots.mjs [http://localhost:1420]
//
// Images go to apps/website/shots/<scene>-<theme>-<vision>.webp.
import { mkdir, writeFile } from "node:fs/promises";

const base = process.argv[2] ?? "http://localhost:1420";
const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright");
const output = new URL("../apps/website/shots/", import.meta.url);

// The figure, the scene it plays, and how many seconds after "play" it looks
// its best (most scenes: once they've finished).
const SCENES = [
  { figure: "streams", demo: "", at: 10 },
  { figure: "plan", demo: "plan", at: 18 },
  { figure: "build", demo: "build", at: 28 },
  { figure: "review", demo: "review", at: 28 },
  { figure: "pull-request", demo: "pr", at: 28 },
  // It goes round and the graph pans along; early on, the whole graph shows.
  { figure: "workflows", demo: "workflow", at: 10 },
];
const THEMES = ["dark", "light"];
const VISIONS = ["standard", "red_green"];
const SIZE = { width: 1280, height: 800 };

const browser = await chromium.launch();
// Chromium encodes the WebP, so nothing else needs installing.
const encoder = await browser.newPage();

async function capture({ figure, demo, at }, theme, vision) {
  const page = await browser.newPage({ viewport: SIZE, colorScheme: theme });
  await page.goto(`${base}/?demo${demo ? `=${demo}` : ""}`);
  await page.waitForTimeout(2500);
  await page.evaluate((value) => {
    window.postMessage({ type: "mergetray-demo:vision", value }, "*");
    window.postMessage("mergetray-demo:play", "*");
  }, vision);
  await page.waitForTimeout(at * 1000);
  const png = await page.screenshot();
  await page.close();
  const webp = await encoder.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.naturalWidth;
    canvas.height = image.naturalHeight;
    canvas.getContext("2d").drawImage(image, 0, 0);
    return canvas.toDataURL("image/webp", 0.82).split(",")[1];
  }, png.toString("base64"));
  const name = `${figure}-${theme}-${vision === "red_green" ? "red-green" : "standard"}.webp`;
  await writeFile(new URL(name, output), Buffer.from(webp, "base64"));
  return name;
}

await mkdir(output, { recursive: true });
const jobs = SCENES.flatMap((scene) =>
  THEMES.flatMap((theme) => VISIONS.map((vision) => [scene, theme, vision])),
);
// A few at a time: each is a whole copy of the app, timed in real seconds.
const queue = [...jobs];
await Promise.all(
  Array.from({ length: 6 }, async () => {
    for (let job = queue.shift(); job; job = queue.shift())
      console.log(await capture(...job));
  }),
);
await browser.close();
