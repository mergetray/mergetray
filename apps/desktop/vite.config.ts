/// <reference types="vitest/config" />
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

// Exclude elkjs (EPL-2.0 OR GPL-3.0-or-later) from Mermaid's desktop bundle.
// Mermaid falls back to its built-in Dagre renderer when ELK layouts are not registered.
function excludeElkLayout(): Plugin {
  const mermaidCoreChunk = /[/\\]mermaid[/\\]dist[/\\]chunks[/\\]mermaid\.core[/\\]/;
  const hasElkImport = /import\(["']\.\/elk-[A-Za-z0-9_-]+\.mjs["']\)/;
  return {
    name: "mergetray-exclude-elkjs",
    enforce: "pre",
    resolveId(source, importer) {
      if (
        source === "elkjs" ||
        source.startsWith("elkjs/") ||
        (importer !== undefined &&
          mermaidCoreChunk.test(importer) &&
          /^\.\/elk-[A-Za-z0-9_-]+\.mjs$/.test(source))
      ) {
        throw new Error(
          `Blocked excluded dependency "${source}"${importer ? ` imported from ${importer}` : ""}.`,
        );
      }
      return null;
    },
    transform(code, id) {
      if (!mermaidCoreChunk.test(id) || !hasElkImport.test(code)) {
        return null;
      }
      const replaced = code
        .replace(
          /import\(["']\.\/elk-[A-Za-z0-9_-]+\.mjs["']\)/g,
          'Promise.reject(new Error("ELK layout is not bundled"))',
        )
        .replace(/\.\.\.elkLayoutLoaders\(\)/g, "");
      return { code: replaced, map: null };
    },
  };
}

// Tauri expects a fixed port and must see Rust compile errors, so don't clear the screen.
export default defineConfig({
  plugins: [excludeElkLayout(), tailwindcss(), react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "safari16",
    // The app loads its bundle from disk, not the network, so Vite's 500 kB
    // web warning doesn't apply. Today it's about 750 kB (xterm, React, and
    // TanStack Query); this still flags it if it suddenly doubles.
    chunkSizeWarningLimit: 1500,
  },
  test: {
    // Vitest empties CSS imports by default; let tests read styles.css as written.
    css: { include: [/\/src\/styles\.css(?:$|\?)/] },
  },
});
