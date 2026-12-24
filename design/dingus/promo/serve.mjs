import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const PROMO_DIR = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(PROMO_DIR, "../../..");
const PORT = Number(process.env.PROMO_PORT || 1499);

const viteEntry = path.join(REPO, "apps/desktop/node_modules/vite/dist/node/index.js");
const { createServer } = await import(pathToFileURL(viteEntry).href);

export async function startPromoServer() {
  const server = await createServer({
    root: path.join(REPO, "apps/desktop"),
    configFile: false,
    logLevel: "error",
    resolve: {
      alias: {
        three: path.join(REPO, "apps/desktop/node_modules/three"),
      },
    },
    server: {
      host: "127.0.0.1",
      port: PORT,
      strictPort: true,
      fs: {
        allow: [REPO],
      },
    },
    plugins: [
      {
        name: "dingus-promo-virtual-files",
        configureServer(srv) {
          srv.middlewares.use(async (req, res, next) => {
            const url = (req.url || "").split("?")[0];
            if (url === "/promo.html" || url === "/") {
              const raw = fs
                .readFileSync(path.join(PROMO_DIR, "promo.html"), "utf8")
                .replaceAll("./promo.css", `/@fs${path.join(PROMO_DIR, "promo.css")}`)
                .replaceAll("./promo.ts", `/@fs${path.join(PROMO_DIR, "promo.ts")}`);
              const html = await srv.transformIndexHtml("/promo.html", raw);
              res.statusCode = 200;
              res.setHeader("Content-Type", "text/html; charset=utf-8");
              res.end(html);
              return;
            }
            if (url === "/mergetray-icon.png") {
              res.statusCode = 200;
              res.setHeader("Content-Type", "image/png");
              res.end(fs.readFileSync(path.join(REPO, "apps/website/icon.png")));
              return;
            }
            next();
          });
        },
      },
    ],
  });

  await server.listen();
  return server;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  await startPromoServer();
  console.log(`Promo server listening on http://127.0.0.1:${PORT}/promo.html`);
}
