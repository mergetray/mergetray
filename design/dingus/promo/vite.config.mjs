// Serves the promo film page and the real app (against its in-memory mock) for the filming scripts.
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import base from "../../../apps/desktop/vite.config.ts";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(here, "../../..");
const desktop = resolve(repo, "apps/desktop");

/** Lets the filming scripts play Dingus's side of the chat, and smooths his spin at film size. */
const forFilm = {
  name: "dingus-promo",
  enforce: "pre",
  transform(code, id) {
    if (id.endsWith("/src/api/mock.ts"))
      return `${code}\nglobalThis.__film = { scriptedReplies, finishTurn, execute, changed, repositories };\n// Every agent installed, so the settings list them all.\nObject.assign(mockAgents, { codex: "/usr/local/bin/codex", claude: "/usr/local/bin/claude", pi: "/usr/local/bin/pi", agy: "/usr/local/bin/agy" });\n`;
    if (id.endsWith("/lib/dingus/scene.ts"))
      return code.replace("MAX_MOMENTS_LARGE = 9", "MAX_MOMENTS_LARGE = 40");
    return null;
  },
};

export default {
  ...base,
  root: desktop,
  cacheDir: "/tmp/dingus-promo/vite",
  plugins: [forFilm, ...base.plugins],
  resolve: { alias: { three: resolve(desktop, "node_modules/three") } },
  server: { port: 5287, strictPort: true, hmr: false, fs: { allow: [repo, "/private/tmp/dingus-promo"] } },
};
