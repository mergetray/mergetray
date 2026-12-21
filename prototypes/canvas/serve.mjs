// Throwaway prototype (docs/VARIATIONS-PLAN.md, step 1). Run: node prototypes/canvas/serve.mjs
// The canvas and the pages it shows run on separate ports, as they would for real.
import { execFileSync } from "node:child_process";
import { createReadStream, existsSync, readFileSync, statSync } from "node:fs";
import { createServer as createHttp } from "node:http";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const desktop = fileURLToPath(new URL("../../apps/desktop", import.meta.url));
const { createServer } = await import(
  new URL("../../apps/desktop/node_modules/vite/dist/node/index.js", import.meta.url).href
);

const HOST = "127.0.0.1";
const CANVAS = 1430;
const APP = 1431;
const SITE = 1432;
const types = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".woff2": "font/woff2",
};

// Delete this folder to rebuild the embedded app after changing it.
const demo = join(desktop, "node_modules/.canvas-demo");
if (!existsSync(join(demo, "index.html")))
  execFileSync(
    process.execPath,
    [
      join(desktop, "node_modules/vite/bin/vite.js"),
      ...["build", "--mode", "demo", "--base", "/demo/", "--outDir", demo, "--emptyOutDir"],
    ],
    { cwd: desktop, stdio: "inherit" },
  );

/** Stands in for the switch and helper script an agent would add with its variants. */
const variants = () => ({
  name: "canvas-prototype",
  enforce: "pre",
  configureServer(server) {
    // The website embeds the app six times at /demo. Full page shows them all,
    // in every variant, so use a built copy: 18 unbundled ones take a minute.
    server.middlewares.use((request, response, next) => {
      const path = new URL(request.url ?? "/", "http://x").pathname;
      if (!/^\/demo(?:\/|$)/.test(path)) return next();
      const file = join(demo, normalize(decodeURIComponent(path.slice(5))) || "/");
      const found = file.startsWith(demo) && existsSync(file) && statSync(file).isFile();
      const send = found ? file : join(demo, "index.html");
      response.writeHead(200, {
        "Content-Type": types[extname(send)] ?? "application/octet-stream",
        "Cache-Control": send.includes("/assets/") ? "max-age=31536000, immutable" : "no-cache",
      });
      createReadStream(send).pipe(response);
    });
  },
  transformIndexHtml: () => [
    { tag: "script", children: readFileSync(join(here, "helper.js"), "utf8"), injectTo: "head-prepend" },
    { tag: "style", children: readFileSync(join(here, "variants.css"), "utf8"), injectTo: "body" },
  ],
});

async function serve(config, port) {
  const server = await createServer({
    configFile: join(desktop, config),
    ...(config === "vite.config.ts" ? { root: desktop } : {}),
    cacheDir: join(desktop, `node_modules/.vite-canvas-${port}`),
    plugins: [variants()],
    server: { host: HOST, port, strictPort: true },
  });
  await server.listen();
}

const files = new Set(["index.html", "canvas.js", "canvas.css"]);
createHttp((request, response) => {
  const name = new URL(request.url ?? "/", "http://x").pathname.slice(1) || "index.html";
  if (!files.has(name) || !existsSync(join(here, name))) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, { "Content-Type": types[extname(name)], "Cache-Control": "no-store" });
  createReadStream(join(here, name)).pipe(response);
}).listen(CANVAS, HOST);

await serve("vite.config.ts", APP);
await serve("vite.website.config.ts", SITE);
console.log(`Canvas: http://${HOST}:${CANVAS}/`);
