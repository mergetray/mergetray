import { fileURLToPath } from "node:url";
import { defineConfig, mergeConfig, type Plugin } from "vite";
import app from "./vite.config";

// The marketing site (apps/website). Its homepage draws the app's module.
const site = (path: string) => fileURLToPath(new URL(`../website/${path}`, import.meta.url));

/**
 * The docs are their own Astro site (apps/docs), published under /docs. In
 * development, run `pnpm dev:docs`; /docs links go to its server. (Proxying
 * doesn't work: its pages load scripts from root paths this server would try
 * to compile.)
 */
function docsInDevelopment(): Plugin {
  return {
    name: "mergetray-docs-redirect",
    configureServer(server) {
      server.middlewares.use((request, response, next) => {
        const url = request.url ?? "";
        if (url !== "/docs" && !url.startsWith("/docs/")) {
          next();
          return;
        }
        response.statusCode = 302;
        response.setHeader("Location", `http://127.0.0.1:4321${url}`);
        response.end();
      });
    },
  };
}

export default mergeConfig(
  app,
  defineConfig({
    plugins: [docsInDevelopment()],
    root: site(""),
    server: {
      // The docs link here, and this redirects to them, by IPv4 address
      // (SiteLinks.astro); "localhost" may bind ::1 instead.
      host: "127.0.0.1",
      port: 8080,
      strictPort: true,
      proxy: {
        // Published releases only exist on the live site; the updates page reads this one.
        "/updates/latest.json": { target: "https://mergetray.com", changeOrigin: true },
      },
    },
    build: { emptyOutDir: false },
  }),
);
