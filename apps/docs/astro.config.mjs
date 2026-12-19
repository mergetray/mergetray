import { defineConfig } from "astro/config";
import starlight from "@astrojs/starlight";
import starlightLlmsTxt from "starlight-llms-txt";

// The docs are one part of mergetray.com. `scripts/build-website.mjs` copies
// this build into the Pages site at /docs, beside the home page and /updates.

export default defineConfig({
  site: "https://mergetray.com",
  base: "/docs",
  trailingSlash: "always",
  // The website's dev server links and redirects here by this IPv4 address.
  server: { host: "127.0.0.1" },
  integrations: [
    starlight({
      title: "MergeTray Docs",
      description:
        "How to install and use MergeTray, a macOS home for streams of work run with coding agents.",
      logo: { src: "../desktop/src-tauri/icons/128x128.png", alt: "" },
      favicon: "/icon.png",
      customCss: ["./src/styles/theme.css"],
      components: {
        // The same links as the rest of mergetray.com's header.
        SocialIcons: "./src/components/SiteLinks.astro",
        // Like the rest of the site, follow the system's light or dark setting.
        ThemeProvider: "./src/components/ThemeProvider.astro",
        ThemeSelect: "./src/components/ThemeSelect.astro",
      },
      head: [
        {
          tag: "link",
          attrs: { rel: "preconnect", href: "https://fonts.googleapis.com" },
        },
        {
          tag: "link",
          attrs: {
            rel: "preconnect",
            href: "https://fonts.gstatic.com",
            crossorigin: true,
          },
        },
        {
          tag: "link",
          attrs: {
            rel: "stylesheet",
            href: "https://fonts.googleapis.com/css2?family=DM+Sans:wght@400;500;600&family=Manrope:wght@500;600;700&display=swap",
          },
        },
        {
          tag: "link",
          attrs: {
            rel: "apple-touch-icon",
            sizes: "180x180",
            href: "/apple-touch-icon.png",
          },
        },
        {
          tag: "meta",
          attrs: {
            property: "og:image",
            content: "https://mergetray.com/og.png",
          },
        },
        {
          tag: "meta",
          attrs: { property: "og:image:type", content: "image/png" },
        },
        {
          tag: "meta",
          attrs: { property: "og:image:width", content: "1200" },
        },
        {
          tag: "meta",
          attrs: { property: "og:image:height", content: "630" },
        },
        {
          tag: "meta",
          attrs: {
            property: "og:image:alt",
            content:
              "MergeTray — open-source macOS harness orchestrator for coding agents, showing a stream with Claude Code and a shared context doc.",
          },
        },
        {
          tag: "meta",
          attrs: {
            name: "twitter:image",
            content: "https://mergetray.com/og.png",
          },
        },
        {
          tag: "meta",
          attrs: {
            name: "twitter:image:alt",
            content:
              "MergeTray — open-source macOS harness orchestrator for coding agents, showing a stream with Claude Code and a shared context doc.",
          },
        },
      ],
      sidebar: [
        {
          label: "Get started",
          items: [
            { label: "Getting started", link: "/" },
            { label: "Installation", slug: "installation" },
          ],
        },
        { label: "Streams", items: [{ autogenerate: { directory: "streams" } }] },
        { label: "Working with agents", items: [{ autogenerate: { directory: "agents" } }] },
        { label: "Code and pull requests", items: [{ autogenerate: { directory: "code" } }] },
        { label: "Workflows", items: [{ autogenerate: { directory: "workflows" } }] },
        { label: "Integrations", items: [{ autogenerate: { directory: "integrations" } }] },
        { label: "Settings and reference", items: [{ autogenerate: { directory: "reference" } }] },
      ],
      plugins: [starlightLlmsTxt({
        projectName: "MergeTray",
        optionalLinks: [{ label: "Guide titles and URLs", url: "https://mergetray.com/docs/guides.txt" }],
      })],
    }),
  ],
});
